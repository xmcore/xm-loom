//! 天梭全局 BLAKE3 内容寻址去重缓存（Global CAS + Zstd 压缩 + LRU 水位线修剪）
//!
//! 消灭全仓百余个孤岛 `node_modules/.vite` 目录，将公共包变换结果与内存微合包快照
//! 统一收敛至 `<monorepo>/target/xm-loom-cas`，并直连 `scripts/cache-guard.mjs` 统一守护。

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const ZSTD_LEVEL: i32 = 3;

/// 全局 CAS 统计快照（供 CLI、Daemon `/__daemon/status` 与 `cache-guard.mjs` 读取）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CasStats {
    pub root_dir: String,
    pub object_count: usize,
    pub snapshot_count: usize,
    pub total_bytes: u64,
    pub hits: u64,
    pub misses: u64,
    pub legacy_vite_dirs: usize,
    pub legacy_vite_bytes: u64,
}

/// LRU 修剪结果报告
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CasPruneReport {
    pub before_bytes: u64,
    pub after_bytes: u64,
    pub removed_files: usize,
    pub reclaimed_bytes: u64,
}

/// 线程安全全局 BLAKE3 内容寻址存储
#[derive(Debug)]
pub struct GlobalCas {
    root: PathBuf,
    hits: AtomicU64,
    misses: AtomicU64,
}

impl GlobalCas {
    /// 打开（并在不存在时创建）`<monorepo>/target/xm-loom-cas`
    pub fn open(monorepo_root: &Path) -> Result<Self> {
        let root = std::env::var("XM_LOOM_CAS_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| monorepo_root.join("target").join("xm-loom-cas"));
        fs::create_dir_all(root.join("objects"))?;
        fs::create_dir_all(root.join("snapshots"))?;
        Ok(Self {
            root,
            hits: AtomicU64::new(0),
            misses: AtomicU64::new(0),
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn daemon_state_path(&self) -> PathBuf {
        self.root.join("daemon.json")
    }

    /// 写入任意字节内容（按 BLAKE3 内容哈希自动去重 + Zstd 压缩原子落盘）
    pub fn put_object(&self, raw: &[u8]) -> Result<String> {
        let hex = blake3::hash(raw).to_hex().to_string();
        let dst = self.object_path(&hex);
        if dst.is_file() {
            touch_mtime(&dst);
            return Ok(hex);
        }
        let compressed = zstd::bulk::compress(raw, ZSTD_LEVEL)?;
        atomic_write(&dst, &compressed)?;
        Ok(hex)
    }

    /// 按 BLAKE3 哈希读取并解压对象
    pub fn get_object(&self, hex: &str) -> Option<Vec<u8>> {
        let src = self.object_path(hex);
        let compressed = fs::read(&src).ok()?;
        let raw = zstd::decode_all(compressed.as_slice()).ok()?;
        touch_mtime(&src);
        self.hits.fetch_add(1, Ordering::Relaxed);
        Some(raw)
    }

    /// 写入结构化快照（如 Vendor 预打包清单 / App 快速冷启索引）
    pub fn put_snapshot<T: Serialize>(&self, key: &str, value: &T) -> Result<()> {
        let json = serde_json::to_vec(value)?;
        let compressed = zstd::bulk::compress(&json, ZSTD_LEVEL)?;
        let dst = self.snapshot_path(key);
        atomic_write(&dst, &compressed)
    }

    /// 读取结构化快照（未命中返回 `None` 并累计 miss）
    pub fn get_snapshot<T: for<'de> Deserialize<'de>>(&self, key: &str) -> Option<T> {
        let src = self.snapshot_path(key);
        let Ok(compressed) = fs::read(&src) else {
            self.misses.fetch_add(1, Ordering::Relaxed);
            return None;
        };
        let Ok(raw) = zstd::decode_all(compressed.as_slice()) else {
            self.misses.fetch_add(1, Ordering::Relaxed);
            return None;
        };
        match serde_json::from_slice::<T>(&raw) {
            Ok(v) => {
                touch_mtime(&src);
                self.hits.fetch_add(1, Ordering::Relaxed);
                Some(v)
            }
            Err(_) => {
                self.misses.fetch_add(1, Ordering::Relaxed);
                None
            }
        }
    }

    /// 统计当前 CAS 占用与（可选）全仓遗留 `.vite` 目录体积
    pub fn stats(&self, monorepo_root: Option<&Path>) -> CasStats {
        let (obj_cnt, obj_bytes) = scan_dir_stats(&self.root.join("objects"));
        let (snap_cnt, snap_bytes) = scan_dir_stats(&self.root.join("snapshots"));
        let (legacy_dirs, legacy_bytes) = monorepo_root
            .map(scan_legacy_vite_caches)
            .unwrap_or((0, 0));

        CasStats {
            root_dir: self.root.to_string_lossy().to_string(),
            object_count: obj_cnt,
            snapshot_count: snap_cnt,
            total_bytes: obj_bytes + snap_bytes,
            hits: self.hits.load(Ordering::Relaxed),
            misses: self.misses.load(Ordering::Relaxed),
            legacy_vite_dirs: legacy_dirs,
            legacy_vite_bytes: legacy_bytes,
        }
    }

    /// 按容量上限（MB）与冷数据过期天数执行 LRU 修剪
    pub fn prune(&self, max_mb: u64, stale_days: u64) -> Result<CasPruneReport> {
        let max_bytes = max_mb.saturating_mul(1024 * 1024);
        let now = SystemTime::now();
        let cutoff = now.checked_sub(Duration::from_secs(stale_days.saturating_mul(86400)));

        let mut entries: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
        for sub in ["objects", "snapshots"] {
            let dir = self.root.join(sub);
            for e in walkdir::WalkDir::new(dir).into_iter().flatten() {
                if !e.file_type().is_file() {
                    continue;
                }
                if let Ok(meta) = e.metadata() {
                    let mtime = meta.modified().unwrap_or(UNIX_EPOCH);
                    entries.push((e.into_path(), meta.len(), mtime));
                }
            }
        }

        let before_bytes: u64 = entries.iter().map(|e| e.1).sum();
        // 最旧优先淘汰（LRU）
        entries.sort_by_key(|e| e.2);

        let mut remaining = before_bytes;
        let mut removed_files = 0usize;
        let mut reclaimed_bytes = 0u64;

        for (path, size, mtime) in entries {
            let is_stale = cutoff.is_some_and(|c| mtime < c);
            if is_stale || remaining > max_bytes {
                if fs::remove_file(&path).is_ok() {
                    remaining = remaining.saturating_sub(size);
                    removed_files += 1;
                    reclaimed_bytes += size;
                }
            }
        }

        Ok(CasPruneReport {
            before_bytes,
            after_bytes: remaining,
            removed_files,
            reclaimed_bytes,
        })
    }

    fn object_path(&self, hex: &str) -> PathBuf {
        let shard = hex.get(..2).unwrap_or("00");
        self.root.join("objects").join(shard).join(format!("{hex}.zst"))
    }

    fn snapshot_path(&self, key: &str) -> PathBuf {
        let safe: String = key
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
            .collect();
        self.root.join("snapshots").join(format!("{safe}.zst"))
    }
}

fn atomic_write(dst: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(p) = dst.parent() {
        fs::create_dir_all(p)?;
    }
    let tmp = dst.with_extension(format!(
        "tmp.{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    fs::write(&tmp, bytes)?;
    if fs::rename(&tmp, dst).is_err() {
        let _ = fs::copy(&tmp, dst);
        let _ = fs::remove_file(&tmp);
    }
    Ok(())
}

fn touch_mtime(path: &Path) {
    if let Ok(f) = fs::OpenOptions::new().write(true).open(path) {
        let _ = f.set_modified(SystemTime::now());
    }
}

fn scan_dir_stats(dir: &Path) -> (usize, u64) {
    let mut count = 0usize;
    let mut bytes = 0u64;
    for e in walkdir::WalkDir::new(dir).into_iter().flatten() {
        if e.file_type().is_file() {
            count += 1;
            bytes += e.metadata().map(|m| m.len()).unwrap_or(0);
        }
    }
    (count, bytes)
}

/// 快速统计 `products/*/node_modules/.vite` 与 `products/*/frontend/node_modules/.vite` 历史孤岛体积
pub fn scan_legacy_vite_caches(monorepo_root: &Path) -> (usize, u64) {
    let products = monorepo_root.join("products");
    let Ok(rd) = fs::read_dir(&products) else { return (0, 0) };
    let mut dirs = 0usize;
    let mut bytes = 0u64;
    for entry in rd.flatten() {
        let p = entry.path();
        if !p.is_dir() {
            continue;
        }
        for sub in ["node_modules/.vite", "frontend/node_modules/.vite"] {
            let candidate = p.join(sub);
            if candidate.is_dir() {
                dirs += 1;
                bytes += scan_dir_stats(&candidate).1;
            }
        }
    }
    (dirs, bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cas_dedup_roundtrip_and_prune() {
        let tmp = std::env::temp_dir().join(format!(
            "xm-loom-cas-test-{}",
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::env::set_var("XM_LOOM_CAS_DIR", &tmp);
        let cas = GlobalCas::open(&tmp).unwrap();
        let payload = b"export const loom = 'fast';".repeat(32);
        let h1 = cas.put_object(&payload).unwrap();
        let h2 = cas.put_object(&payload).unwrap();
        assert_eq!(h1, h2);
        assert_eq!(cas.get_object(&h1).unwrap(), payload);
        cas.put_snapshot("demo", &vec!["a", "b"]).unwrap();
        let snap: Vec<String> = cas.get_snapshot("demo").unwrap();
        assert_eq!(snap, vec!["a", "b"]);
        let st = cas.stats(None);
        assert_eq!(st.object_count, 1);
        assert_eq!(st.snapshot_count, 1);
        let rep = cas.prune(0, 30).unwrap();
        assert_eq!(rep.removed_files, 2);
        let _ = fs::remove_dir_all(&tmp);
        std::env::remove_var("XM_LOOM_CAS_DIR");
    }
}
