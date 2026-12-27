//! 全仓共享内存池（Single Workspace Daemon 核心底座）
//!
//! 让全仓并发挂载的 N 个产品 100% 共享：
//! 1. Qore 单模块编译缓存（按源码内容 BLAKE3 哈希去重，`Arc<str>` 零复制）
//! 2. 内容寻址静态资产与预打包 Vendor Chunk Blob 池（`Arc<[u8]>` 零冗余驻留）
//! 3. 全局 BLAKE3 CAS 持久化存储句柄

use crate::cas::GlobalCas;
use anyhow::Result;
use dashmap::DashMap;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// 共享内存池实时指标（供 `/__daemon/status` 与压测脚本采样）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SharedPoolMetrics {
    pub qore_cache_entries: usize,
    pub qore_cache_hits: u64,
    pub qore_cache_misses: u64,
    pub blob_entries: usize,
    pub blob_unique_bytes: u64,
    pub vendor_bundles_cached: usize,
}

/// 进程级全局共享编译产物与 Blob 池
#[derive(Debug)]
pub struct WorkspaceSharedPool {
    pub cas: Arc<GlobalCas>,
    /// `BLAKE3(code + filename_ext)` -> 编译后的 Qore TS 代码
    qore_transforms: DashMap<[u8; 32], Arc<str>>,
    /// `BLAKE3(bytes)` -> 去重后的文件字节（Vendor chunk、字体、WASM 等跨产品只驻留 1 份）
    blobs: DashMap<[u8; 32], Arc<[u8]>>,
    /// `vendor_fingerprint` -> 已加载到内存的预打包 Vendor 映射表（URL 路径 -> Blob 哈希）
    vendor_index: DashMap<String, Arc<VendorBundleRecord>>,
    qore_hits: AtomicU64,
    qore_misses: AtomicU64,
}

/// 单个共享 Vendor 预打包快照（可被多个同依赖产品直接 0ms 复用，也可序列化进 GlobalCas）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VendorBundleRecord {
    pub fingerprint: String,
    /// `bare_specifier`（如 `@xm/ui`） -> 浏览器请求路径（如 `/__loom/v/e-ab12cd34.js`）
    pub spec_to_url: std::collections::BTreeMap<String, String>,
    /// `url_path`（不含前导斜杠，如 `__loom/v/e-ab12cd34.js`） -> `(mime, blake3_hex)`
    pub files: std::collections::BTreeMap<String, (String, String)>,
    /// Vendor 阶段静态导入 CSS（@xm/tokens、组件库样式等，始终位于 BASE_RESET_CSS 之后）
    pub imported_css: String,
    /// Vendor 阶段按需图标 CSS（参与与 App 层统一层叠排序）
    pub icons_css: String,
    /// Vendor 阶段原子实用类 CSS（参与与 App 层统一层叠排序，避免 @media 被后置基础类覆盖）
    pub utility_css: String,
    /// Vendor 阶段已覆盖的图标集合（避免 App 层重复编译）
    pub css_icons: Vec<String>,
}

impl WorkspaceSharedPool {
    pub fn new(monorepo_root: &Path) -> Result<Self> {
        let cas = Arc::new(GlobalCas::open(monorepo_root)?);
        Ok(Self {
            cas,
            qore_transforms: DashMap::new(),
            blobs: DashMap::new(),
            vendor_index: DashMap::new(),
            qore_hits: AtomicU64::new(0),
            qore_misses: AtomicU64::new(0),
        })
    }

    /// 查询或插入 Qore 单模块编译缓存（全仓所有产品并发共享）
    pub fn get_qore_transform(&self, key: &[u8; 32]) -> Option<Arc<str>> {
        if let Some(hit) = self.qore_transforms.get(key) {
            self.qore_hits.fetch_add(1, Ordering::Relaxed);
            return Some(Arc::clone(hit.value()));
        }
        self.qore_misses.fetch_add(1, Ordering::Relaxed);
        None
    }

    pub fn put_qore_transform(&self, key: [u8; 32], code: Arc<str>) {
        self.qore_transforms.insert(key, code);
    }

    /// 将字节内容放入内存去重 Blob 池并可选落盘至 GlobalCas，返回 64 位 BLAKE3 Hex
    pub fn intern_blob(&self, bytes: Vec<u8>, persist_cas: bool) -> Result<String> {
        let hash = blake3::hash(&bytes);
        let key = *hash.as_bytes();
        let hex = hash.to_hex().to_string();
        if !self.blobs.contains_key(&key) {
            let arc: Arc<[u8]> = Arc::from(bytes);
            if persist_cas {
                let _ = self.cas.put_object(&arc);
            }
            self.blobs.insert(key, arc);
        }
        Ok(hex)
    }

    /// 按 BLAKE3 Hex 取出内存 Blob；若内存未驻留则透明回源 GlobalCas 并热填内存
    pub fn fetch_blob(&self, hex: &str) -> Option<Arc<[u8]>> {
        let key = parse_hex_32(hex)?;
        if let Some(hit) = self.blobs.get(&key) {
            return Some(Arc::clone(hit.value()));
        }
        let raw = self.cas.get_object(hex)?;
        let arc: Arc<[u8]> = Arc::from(raw);
        self.blobs.insert(key, Arc::clone(&arc));
        Some(arc)
    }

    /// 查询已缓存的 Vendor 预打包（优先内存，其次磁盘 GlobalCas）
    pub fn get_vendor_bundle(&self, fingerprint: &str) -> Option<Arc<VendorBundleRecord>> {
        if let Some(hit) = self.vendor_index.get(fingerprint) {
            return Some(Arc::clone(hit.value()));
        }
        let snap_key = format!("vendor-{fingerprint}");
        let rec: VendorBundleRecord = self.cas.get_snapshot(&snap_key)?;
        // 验证所有引用的对象仍存在于 CAS 中（防止修剪后出现残缺快照）
        for (_, (_, hex)) in &rec.files {
            if self.fetch_blob(hex).is_none() {
                return None;
            }
        }
        let arc = Arc::new(rec);
        self.vendor_index.insert(fingerprint.to_string(), Arc::clone(&arc));
        Some(arc)
    }

    pub fn put_vendor_bundle(&self, record: VendorBundleRecord) -> Arc<VendorBundleRecord> {
        let snap_key = format!("vendor-{}", record.fingerprint);
        let _ = self.cas.put_snapshot(&snap_key, &record);
        let fp = record.fingerprint.clone();
        let arc = Arc::new(record);
        self.vendor_index.insert(fp, Arc::clone(&arc));
        arc
    }

    /// 当 `packages/frontend/*` 下公共包被编辑时，失效对应 Vendor 内存索引
    pub fn invalidate_all_vendors(&self) {
        self.vendor_index.clear();
    }

    pub fn metrics(&self) -> SharedPoolMetrics {
        let mut unique_bytes = 0u64;
        for entry in self.blobs.iter() {
            unique_bytes += entry.value().len() as u64;
        }
        SharedPoolMetrics {
            qore_cache_entries: self.qore_transforms.len(),
            qore_cache_hits: self.qore_hits.load(Ordering::Relaxed),
            qore_cache_misses: self.qore_misses.load(Ordering::Relaxed),
            blob_entries: self.blobs.len(),
            blob_unique_bytes: unique_bytes,
            vendor_bundles_cached: self.vendor_index.len(),
        }
    }
}

fn parse_hex_32(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for i in 0..32 {
        out[i] = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}
