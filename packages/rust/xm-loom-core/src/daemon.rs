//! 天梭全仓唯一共享 Workspace Daemon（单守护进程并发挂载多产品 · 共享内存池与全局 CAS）

use crate::config::LoomBuildConfig;
use crate::daemon_client::{
    current_exe_stamp, current_process_rss_bytes, DaemonHealth, DaemonStatus, MountRequest,
    MountResponse, UnmountRequest,
};
use crate::dev_cache::WorkspaceSharedPool;
use crate::dev_scan::compute_workspace_packages_stamp;
use crate::dev_server::{mount_dev_server, MountedDevServer, MountedProductSummary};
use anyhow::Result;
use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use dashmap::DashMap;
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

struct DaemonState {
    monorepo_root: PathBuf,
    daemon_port: u16,
    exe_stamp: String,
    started: Instant,
    pool: Arc<WorkspaceSharedPool>,
    packages_stamp: Arc<RwLock<String>>,
    mounted: DashMap<String, MountedDevServer>,
    shutdown_tx: std::sync::Mutex<Option<oneshot::Sender<()>>>,
}

impl DaemonState {
    fn health(&self) -> DaemonHealth {
        DaemonHealth {
            ok: true,
            pid: std::process::id(),
            daemon_port: self.daemon_port,
            monorepo_root: self.monorepo_root.to_string_lossy().to_string(),
            uptime_ms: self.started.elapsed().as_millis(),
            rss_bytes: current_process_rss_bytes(),
            mounted_count: self.mounted.len(),
            exe_stamp: self.exe_stamp.clone(),
        }
    }
}

/// 启动全仓唯一共享 Workspace Daemon（直到收到 `Ctrl+C` 或 `/__daemon/shutdown`）
pub async fn run_workspace_daemon(monorepo_root: PathBuf, daemon_port: u16) -> Result<()> {
    let pool = Arc::new(WorkspaceSharedPool::new(&monorepo_root)?);
    let initial_stamp = compute_workspace_packages_stamp(&monorepo_root);
    let packages_stamp = Arc::new(RwLock::new(initial_stamp));
    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();

    let state = Arc::new(DaemonState {
        monorepo_root: monorepo_root.clone(),
        daemon_port,
        exe_stamp: current_exe_stamp(),
        started: Instant::now(),
        pool: Arc::clone(&pool),
        packages_stamp: Arc::clone(&packages_stamp),
        mounted: DashMap::new(),
        shutdown_tx: std::sync::Mutex::new(Some(shutdown_tx)),
    });

    // 全仓唯一共享包监听器：`packages/frontend/*/src` 改动时联动刷新所有受影响产品
    let _pkg_watcher = spawn_shared_packages_watcher(Arc::clone(&state)).ok();

    let addr = SocketAddr::from(([127, 0, 0, 1], daemon_port));
    let listener = TcpListener::bind(addr)
        .await
        .map_err(|e| anyhow::anyhow!("天梭 Daemon 绑定 127.0.0.1:{daemon_port} 失败: {e}"))?;

    let meta = serde_json::json!({
        "pid": std::process::id(),
        "port": daemon_port,
        "monorepoRoot": monorepo_root.to_string_lossy(),
    });
    let _ = std::fs::write(pool.cas.daemon_state_path(), serde_json::to_vec_pretty(&meta)?);

    let app = Router::new()
        .route("/__daemon/health", get(handle_health))
        .route("/__daemon/status", get(handle_status))
        .route("/__daemon/mount", post(handle_mount))
        .route("/__daemon/unmount", post(handle_unmount))
        .route("/__daemon/shutdown", post(handle_shutdown))
        .with_state(Arc::clone(&state));

    println!(
        "[xm-loom daemon] 全仓共享守护进程已启动 | PID {} | 管理端点 http://127.0.0.1:{} | CAS {}",
        std::process::id(),
        daemon_port,
        pool.cas.root().display()
    );

    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            tokio::select! {
                _ = shutdown_rx => {},
                _ = tokio::signal::ctrl_c() => {},
            }
        })
        .await?;

    let keys: Vec<String> = state.mounted.iter().map(|e| e.key().clone()).collect();
    for k in keys {
        if let Some((_, srv)) = state.mounted.remove(&k) {
            srv.shutdown();
        }
    }
    let _ = std::fs::remove_file(pool.cas.daemon_state_path());
    Ok(())
}

fn spawn_shared_packages_watcher(state: Arc<DaemonState>) -> Result<RecommendedWatcher> {
    use notify::event::ModifyKind;
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    let pkg_dir = state.monorepo_root.join("packages/frontend");

    let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        let Ok(ev) = res else { return };
        if matches!(ev.kind, EventKind::Modify(ModifyKind::Metadata(_))) {
            return;
        }
        if !matches!(ev.kind, EventKind::Modify(_) | EventKind::Create(_) | EventKind::Remove(_)) {
            return;
        }
        for p in ev.paths {
            let s = p.to_string_lossy().replace('\\', "/");
            if s.contains("/src/")
                && !s.contains("/node_modules/")
                && !s.contains("/dist/")
                && !s.contains("/__tests__/")
                && !s.ends_with(".test.ts")
                && !s.ends_with(".test.tsx")
                && !s.ends_with(".md")
            {
                let _ = tx.send(s);
            }
        }
    })?;
    if pkg_dir.is_dir() {
        watcher.watch(&pkg_dir, RecursiveMode::Recursive)?;
    }

    tokio::spawn(async move {
        while let Some(first) = rx.recv().await {
            tokio::time::sleep(Duration::from_millis(80)).await;
            while rx.try_recv().is_ok() {}
            let new_stamp = compute_workspace_packages_stamp(&state.monorepo_root);
            let stamp_changed = {
                let mut guard = state.packages_stamp.write().unwrap();
                if *guard == new_stamp {
                    false
                } else {
                    *guard = new_stamp;
                    true
                }
            };
            if !stamp_changed {
                continue;
            }
            state.pool.invalidate_all_vendors();
            let keys: Vec<String> = state.mounted.iter().map(|e| e.key().clone()).collect();
            for k in keys {
                if let Some(entry) = state.mounted.get(&k) {
                    let _ = entry.value().trigger_full_rebuild(&first).await;
                }
            }
        }
    });
    Ok(watcher)
}

async fn handle_health(State(state): State<Arc<DaemonState>>) -> Json<DaemonHealth> {
    Json(state.health())
}

async fn handle_status(State(state): State<Arc<DaemonState>>) -> Json<DaemonStatus> {
    let products: Vec<MountedProductSummary> = state
        .mounted
        .iter()
        .map(|e| e.value().summary())
        .collect();
    Json(DaemonStatus {
        health: state.health(),
        pool: state.pool.metrics(),
        cas: state.pool.cas.stats(None),
        products,
    })
}

async fn handle_mount(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<MountRequest>,
) -> Result<Json<MountResponse>, (StatusCode, String)> {
    let cfg = LoomBuildConfig::discover(
        PathBuf::from(&req.product_dir),
        Some(state.monorepo_root.clone()),
        req.product_key.clone(),
        Some("/".to_string()),
        false,
        req.is_tauri,
    )
    .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;

    let port = cfg.resolve_dev_port(req.port);
    if let Some(existing) = state.mounted.get(&cfg.product_key) {
        if existing.state.port == port {
            return Ok(Json(MountResponse {
                ok: true,
                reused: true,
                summary: existing.summary(),
            }));
        }
    }
    if let Some((_, old)) = state.mounted.remove(&cfg.product_key) {
        old.shutdown();
    }

    let srv = mount_dev_server(
        cfg.clone(),
        port,
        req.kill_port,
        Arc::clone(&state.pool),
        Arc::clone(&state.packages_stamp),
    )
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let summary = srv.summary();
    state.mounted.insert(cfg.product_key.clone(), srv);
    Ok(Json(MountResponse {
        ok: true,
        reused: false,
        summary,
    }))
}

async fn handle_unmount(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<UnmountRequest>,
) -> Json<serde_json::Value> {
    let removed = if let Some((_, srv)) = state.mounted.remove(&req.product_key) {
        srv.shutdown();
        true
    } else {
        false
    };
    Json(serde_json::json!({ "ok": true, "removed": removed, "productKey": req.product_key }))
}

async fn handle_shutdown(State(state): State<Arc<DaemonState>>) -> Json<serde_json::Value> {
    if let Some(tx) = state.shutdown_tx.lock().unwrap().take() {
        let _ = tx.send(());
    }
    Json(serde_json::json!({ "ok": true }))
}
