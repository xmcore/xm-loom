//! 纯 Rust Axum HTTP + WebSocket HMR 单产品开发服务器生命周期与文件监听

use crate::config::LoomBuildConfig;
use crate::dev_bundler::{compile_dev_full, compile_dev_incremental, DevBundleSnapshot, DevCompileStats};
use crate::dev_cache::{VendorBundleRecord, WorkspaceSharedPool};
use crate::dev_html::read_product_favicon_svg;
use crate::dev_http::{
    fallback_handler, favicon_handler, info_handler, style_handler, ws_hmr_handler,
};
use crate::dev_proxy::DevProxyEngine;
use anyhow::Result;
use axum::routing::get;
use axum::Router;
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::{broadcast, oneshot, RwLock as AsyncRwLock};

/// 产品运行态摘要（供 `/__loom/info` 与 `/__daemon/status` 返回）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MountedProductSummary {
    pub product_key: String,
    pub product_dir: String,
    pub port: u16,
    pub url: String,
    pub revision: u64,
    pub hmr_count: u64,
    pub last_hmr_ms: u64,
    pub proxy_routes: usize,
    pub stats: DevCompileStats,
}

/// 正在运行的单产品 Dev Server 句柄
pub struct MountedDevServer {
    pub state: Arc<DevProductState>,
    shutdown_tx: Option<oneshot::Sender<()>>,
    _watcher: Option<RecommendedWatcher>,
}

impl MountedDevServer {
    pub fn summary(&self) -> MountedProductSummary {
        self.state.summary()
    }

    pub async fn trigger_full_rebuild(&self, reason: &str) -> Result<u64> {
        self.state.rebuild_and_broadcast(true, vec![reason.to_string()]).await
    }

    pub fn shutdown(mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        self._watcher = None;
    }
}

pub struct DevProductState {
    pub cfg: LoomBuildConfig,
    pub port: u16,
    pub pool: Arc<WorkspaceSharedPool>,
    pub packages_stamp: Arc<RwLock<String>>,
    pub snapshot: AsyncRwLock<DevBundleSnapshot>,
    pub spatial_boot: AsyncRwLock<Option<Arc<VendorBundleRecord>>>,
    pub revision: AtomicU64,
    pub hmr_count: AtomicU64,
    pub last_hmr_ms: AtomicU64,
    pub favicon_svg: Option<Arc<[u8]>>,
    pub proxy: DevProxyEngine,
    pub hmr_tx: broadcast::Sender<String>,
}

impl DevProductState {
    pub fn summary(&self) -> MountedProductSummary {
        let stats = self.snapshot.try_read().map(|s| s.stats.clone()).unwrap_or(DevCompileStats {
            vendor_cache_hit: false, vendor_ms: 0, app_ms: 0, total_ms: 0,
            vendor_entries: 0, app_files_count: 0, style_css_bytes: 0,
        });
        MountedProductSummary {
            product_key: self.cfg.product_key.clone(),
            product_dir: self.cfg.product_dir.to_string_lossy().to_string(),
            port: self.port, url: format!("http://127.0.0.1:{}", self.port),
            revision: self.revision.load(Ordering::Relaxed),
            hmr_count: self.hmr_count.load(Ordering::Relaxed),
            last_hmr_ms: self.last_hmr_ms.load(Ordering::Relaxed),
            proxy_routes: self.proxy.route_count(), stats,
        }
    }

    pub async fn rebuild_and_broadcast(&self, force_vendor: bool, changed: Vec<String>) -> Result<u64> {
        let stamp = self.packages_stamp.read().unwrap().clone();
        let (prev_vendor, prev_js_hash, prev_css_hash) = {
            let g = self.snapshot.read().await;
            (Arc::clone(&g.vendor), g.app_js_hash.clone(), g.style_css_hash.clone())
        };

        let next = if force_vendor {
            compile_dev_full(&self.cfg, &self.pool, &stamp, self.port).await?
        } else {
            compile_dev_incremental(&self.cfg, &self.pool, &prev_vendor, &stamp, self.port).await?
        };

        let elapsed_ms = next.stats.total_ms as u64;
        // 严格按 BLAKE3 产物内容哈希比对：修改无关公共包或文件无实质变更时绝不误发 full-reload 闪屏！
        let vendor_bytes_changed = next.vendor.files != prev_vendor.files
            || next.vendor.imported_css != prev_vendor.imported_css
            || next.vendor.utility_css != prev_vendor.utility_css;
        let js_changed = next.app_js_hash != prev_js_hash || vendor_bytes_changed;
        let css_changed = next.style_css_hash != prev_css_hash;
        let css_text = if css_changed && !js_changed {
            Some(String::from_utf8_lossy(&next.style_css).into_owned())
        } else {
            None
        };

        {
            let mut w = self.snapshot.write().await;
            *w = next;
        }
        if force_vendor && vendor_bytes_changed {
            *self.spatial_boot.write().await = None;
        }
        if !js_changed && !css_changed {
            return Ok(elapsed_ms);
        }
        let rev = self.revision.fetch_add(1, Ordering::Relaxed) + 1;
        self.hmr_count.fetch_add(1, Ordering::Relaxed);
        self.last_hmr_ms.store(elapsed_ms, Ordering::Relaxed);

        let payload = if !js_changed && css_changed {
            serde_json::json!({
                "type": "css-update", "rev": rev, "elapsedMs": elapsed_ms,
                "changed": changed, "css": css_text.unwrap_or_default(),
            })
        } else {
            serde_json::json!({
                "type": "full-reload", "rev": rev, "elapsedMs": elapsed_ms,
                "changed": changed, "cssChanged": css_changed,
            })
        };
        let _ = self.hmr_tx.send(payload.to_string());
        Ok(elapsed_ms)
    }
}

/// 启动单个产品的纯 Rust Dev Server（可被 Daemon 动态并发调用，也可单进程运行）
pub async fn mount_dev_server(
    cfg: LoomBuildConfig,
    port: u16,
    kill_port: bool,
    pool: Arc<WorkspaceSharedPool>,
    packages_stamp: Arc<RwLock<String>>,
) -> Result<MountedDevServer> {
    crate::portal_hooks::sync_portal_screenshot_manifest(&cfg);
    let stamp = packages_stamp.read().unwrap().clone();
    let initial = compile_dev_full(&cfg, &pool, &stamp, port).await?;
    let favicon_svg = read_product_favicon_svg(&cfg).map(Arc::from);
    let proxy = DevProxyEngine::new(&cfg.monorepo_root, &cfg.product_dir, &cfg.product_key);
    let (hmr_tx, _) = broadcast::channel::<String>(64);

    let state = Arc::new(DevProductState {
        cfg: cfg.clone(),
        port,
        pool,
        packages_stamp,
        snapshot: AsyncRwLock::new(initial),
        spatial_boot: AsyncRwLock::new(None),
        revision: AtomicU64::new(1),
        hmr_count: AtomicU64::new(0),
        last_hmr_ms: AtomicU64::new(0),
        favicon_svg,
        proxy,
        hmr_tx,
    });

    let listener = bind_with_optional_kill(port, kill_port).await?;
    let app = Router::new()
        .route("/__loom_hmr", get(ws_hmr_handler))
        .route("/__loom/info", get(info_handler))
        .route("/__loom/style.css", get(style_handler))
        .route("/favicon.svg", get(favicon_handler))
        .route("/favicon.ico", get(favicon_handler))
        .route("/logo.svg", get(favicon_handler))
        .fallback(fallback_handler)
        .layer(axum::extract::DefaultBodyLimit::max(512 * 1024 * 1024))
        .with_state(Arc::clone(&state));

    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async {
                let _ = shutdown_rx.await;
            })
            .await;
    });

    let watcher = spawn_src_watcher(Arc::clone(&state)).ok();
    Ok(MountedDevServer {
        state,
        shutdown_tx: Some(shutdown_tx),
        _watcher: watcher,
    })
}

fn spawn_src_watcher(state: Arc<DevProductState>) -> Result<RecommendedWatcher> {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    let product_dir = state.cfg.product_dir.clone();
    let src_dir = product_dir.join("src");

    let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        let Ok(ev) = res else { return };
        if matches!(ev.kind, EventKind::Modify(notify::event::ModifyKind::Metadata(_))) {
            return;
        }
        if !matches!(ev.kind, EventKind::Modify(_) | EventKind::Create(_) | EventKind::Remove(_)) {
            return;
        }
        for p in ev.paths {
            let s = p.to_string_lossy().replace('\\', "/");
            if s.contains("/node_modules/") || s.contains("/dist/") || s.contains("/.git/")
                || s.ends_with(".test.ts") || s.ends_with(".test.tsx")
            { continue; }
            let rel = p
                .strip_prefix(&product_dir)
                .map(|r| r.to_string_lossy().replace('\\', "/"))
                .unwrap_or(s);
            let _ = tx.send(rel);
        }
    })?;
    if src_dir.is_dir() {
        watcher.watch(&src_dir, RecursiveMode::Recursive)?;
    }
    for extra in ["index.html", "loom.config.json"] {
        let p = state.cfg.product_dir.join(extra);
        if p.is_file() {
            let _ = watcher.watch(&p, RecursiveMode::NonRecursive);
        }
    }

    tokio::spawn(async move {
        while let Some(first) = rx.recv().await {
            let mut changed = vec![first];
            tokio::time::sleep(Duration::from_millis(25)).await;
            while let Ok(more) = rx.try_recv() {
                if !changed.contains(&more) {
                    changed.push(more);
                }
            }
            let _ = state.rebuild_and_broadcast(false, changed).await;
        }
    });
    Ok(watcher)
}

async fn bind_with_optional_kill(port: u16, kill_port: bool) -> Result<TcpListener> {
    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    match TcpListener::bind(addr).await {
        Ok(l) => Ok(l),
        Err(_) if kill_port => {
            kill_port_owner_silent(port);
            tokio::time::sleep(Duration::from_millis(180)).await;
            Ok(TcpListener::bind(addr).await?)
        }
        Err(e) => Err(anyhow::anyhow!("绑定开发端口 {port} 失败（可传 --kill-port 自动清理）: {e}")),
    }
}

fn kill_port_owner_silent(port: u16) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let my_pid = std::process::id();
        let script = format!(
            "Get-NetTCPConnection -LocalPort {port} -State Listen -ErrorAction SilentlyContinue | ForEach-Object {{ if ($_.OwningProcess -ne {my_pid} -and $_.OwningProcess -gt 4) {{ Stop-Process -Id $_.OwningProcess -Force -ErrorAction SilentlyContinue }} }}"
        );
        let _ = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    }
    #[cfg(not(windows))]
    {
        let _ = port;
    }
}
