//! `xm-loom dev | daemon | cas` 开发服务器、全仓共享守护进程与全局 CAS 子命令

use anyhow::{bail, Result};
use std::env;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::Duration;
use xm_loom_core::{
    compute_workspace_packages_stamp, ensure_daemon_running, mount_dev_server, resolve_daemon_port,
    run_workspace_daemon, DaemonStatus, GlobalCas, LoomBuildConfig, MountRequest, MountResponse,
    UnmountRequest, WorkspaceSharedPool,
};

pub fn cmd_dev(args: &[String], flag_value: fn(&[String], &str) -> Option<String>) -> Result<()> {
    let product_dir = args
        .iter()
        .find(|a| !a.starts_with('-'))
        .map(PathBuf::from)
        .unwrap_or_else(|| env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

    let root = flag_value(args, "--root").map(PathBuf::from);
    let key = flag_value(args, "--product-key");
    let explicit_port = flag_value(args, "--port").and_then(|s| s.parse::<u16>().ok());
    let daemon_port = resolve_daemon_port(
        flag_value(args, "--daemon-port").and_then(|s| s.parse::<u16>().ok()),
    );
    let standalone = args.iter().any(|a| a == "--standalone");
    let kill_port = args.iter().any(|a| a == "--kill-port");
    let is_tauri = args.iter().any(|a| a == "--tauri")
        || env::var("TAURI_ENV_PLATFORM").is_ok()
        || env::var("TAURI_PLATFORM").is_ok();

    let cfg = LoomBuildConfig::discover(product_dir, root, key, Some("/".into()), false, is_tauri)?;
    let port = cfg.resolve_dev_port(explicit_port);

    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    if standalone {
        return rt.block_on(run_standalone_dev(cfg, port, kill_port));
    }
    rt.block_on(run_daemon_attached_dev(cfg, port, daemon_port, kill_port, is_tauri))
}

async fn run_standalone_dev(cfg: LoomBuildConfig, port: u16, kill_port: bool) -> Result<()> {
    let pool = Arc::new(WorkspaceSharedPool::new(&cfg.monorepo_root)?);
    let stamp = Arc::new(RwLock::new(compute_workspace_packages_stamp(&cfg.monorepo_root)));
    let srv = mount_dev_server(cfg, port, kill_port, pool, stamp).await?;
    let s = srv.summary();
    println!(
        "[xm-loom dev] (独立模式) {} 就绪 -> {} | 冷启 {} ms (Vendor {} ms {}, App {} ms) | 反代 {} 条",
        s.product_key,
        s.url,
        s.stats.total_ms,
        s.stats.vendor_ms,
        if s.stats.vendor_cache_hit { "CAS命中" } else { "首编" },
        s.stats.app_ms,
        s.proxy_routes,
    );
    let _ = tokio::signal::ctrl_c().await;
    srv.shutdown();
    Ok(())
}

async fn run_daemon_attached_dev(
    cfg: LoomBuildConfig,
    port: u16,
    daemon_port: u16,
    kill_port: bool,
    is_tauri: bool,
) -> Result<()> {
    let health = ensure_daemon_running(&cfg.monorepo_root, daemon_port).await?;
    let client = reqwest::Client::builder().timeout(Duration::from_secs(60)).build()?;
    let mount_url = format!("http://127.0.0.1:{daemon_port}/__daemon/mount");
    let req = MountRequest {
        product_dir: cfg.product_dir.to_string_lossy().to_string(),
        product_key: Some(cfg.product_key.clone()),
        port: Some(port),
        is_tauri,
        kill_port,
    };
    let resp = client.post(&mount_url).json(&req).send().await?;
    if !resp.status().is_success() {
        let text = resp.text().await.unwrap_or_default();
        bail!("挂载至全仓共享 Daemon 失败: {text}");
    }
    let mounted: MountResponse = resp.json().await?;
    let s = mounted.summary;
    println!(
        "[xm-loom dev] (全仓共享 Daemon PID {}) {} 就绪 -> {} | 耗时 {} ms (Vendor {} ms {}, App {} ms) | 反代 {} 条{}",
        health.pid,
        s.product_key,
        s.url,
        s.stats.total_ms,
        s.stats.vendor_ms,
        if s.stats.vendor_cache_hit { "CAS/内存命中" } else { "首编入池" },
        s.stats.app_ms,
        s.proxy_routes,
        if mounted.reused { " [复用已有挂载]" } else { "" },
    );

    // 轻量自愈保活：若 Daemon 异常退出/重启或本产品挂载意外丢失，自动拉起并重新挂载
    let status_url = format!("http://127.0.0.1:{daemon_port}/__daemon/status");
    let monorepo_root = cfg.monorepo_root.clone();
    let product_key = s.product_key.clone();
    let probe_client = reqwest::Client::builder().timeout(Duration::from_secs(2)).build()?;
    let mut tick = tokio::time::interval(Duration::from_secs(3));
    tick.tick().await;
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => break,
            _ = tick.tick() => {
                let alive = match probe_client.get(&status_url).send().await {
                    Ok(resp) if resp.status().is_success() => resp
                        .json::<DaemonStatus>()
                        .await
                        .map(|st| st.products.iter().any(|p| p.product_key == product_key && p.port == port))
                        .unwrap_or(false),
                    _ => false,
                };
                if !alive {
                    if let Ok(new_health) = ensure_daemon_running(&monorepo_root, daemon_port).await {
                        if let Ok(resp) = client.post(&mount_url).json(&req).send().await {
                            if resp.status().is_success() {
                                if let Ok(remounted) = resp.json::<MountResponse>().await {
                                    println!(
                                        "[xm-loom dev] (Daemon PID {}) 检测到挂载丢失，已自动自愈恢复 {} -> {}",
                                        new_health.pid,
                                        remounted.summary.product_key,
                                        remounted.summary.url,
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    let unmount_url = format!("http://127.0.0.1:{daemon_port}/__daemon/unmount");
    let _ = client
        .post(&unmount_url)
        .json(&UnmountRequest { product_key: s.product_key })
        .send()
        .await;
    Ok(())
}

pub fn cmd_daemon(args: &[String], flag_value: fn(&[String], &str) -> Option<String>) -> Result<()> {
    let sub = args.first().map(|s| s.as_str()).unwrap_or("start");
    let daemon_port = resolve_daemon_port(
        flag_value(args, "--port")
            .or_else(|| flag_value(args, "--daemon-port"))
            .and_then(|s| s.parse::<u16>().ok()),
    );
    let root = flag_value(args, "--root")
        .map(PathBuf::from)
        .unwrap_or_else(|| env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let as_json = args.iter().any(|a| a == "--json");

    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    match sub {
        "status" => rt.block_on(async move {
            let client = reqwest::Client::builder().timeout(Duration::from_secs(3)).build()?;
            let url = format!("http://127.0.0.1:{daemon_port}/__daemon/status");
            let status: DaemonStatus = client.get(&url).send().await?.json().await?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&status)?);
            } else {
                println!(
                    "[xm-loom daemon] PID {} | 端口 {} | RSS {:.1} MB | 已挂载 {} 产品 | 共享Qore缓存 {} (命中 {}) | Blob池 {} ({:.1} MB)",
                    status.health.pid,
                    status.health.daemon_port,
                    status.health.rss_bytes as f64 / 1024.0 / 1024.0,
                    status.products.len(),
                    status.pool.qore_cache_entries,
                    status.pool.qore_cache_hits,
                    status.pool.blob_entries,
                    status.pool.blob_unique_bytes as f64 / 1024.0 / 1024.0,
                );
                for p in &status.products {
                    println!("  - {} -> {} (rev {}, HMR {} 次, 最近 {} ms)", p.product_key, p.url, p.revision, p.hmr_count, p.last_hmr_ms);
                }
            }
            Ok(())
        }),
        "stop" | "shutdown" => rt.block_on(async move {
            let client = reqwest::Client::builder().timeout(Duration::from_secs(3)).build()?;
            let url = format!("http://127.0.0.1:{daemon_port}/__daemon/shutdown");
            let _ = client.post(&url).send().await?;
            println!("[xm-loom daemon] 已发送优雅停机指令 (127.0.0.1:{daemon_port})");
            Ok(())
        }),
        "start" | "--port" | "--root" | "--daemon-port" => {
            rt.block_on(run_workspace_daemon(root, daemon_port))
        }
        other => bail!("未知 daemon 子命令: {other}（支持 start | status | stop）"),
    }
}

pub fn cmd_cas(args: &[String], flag_value: fn(&[String], &str) -> Option<String>) -> Result<()> {
    let sub = args.first().map(|s| s.as_str()).unwrap_or("stats");
    let root = flag_value(args, "--root")
        .map(PathBuf::from)
        .unwrap_or_else(|| env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let as_json = args.iter().any(|a| a == "--json");
    let cas = GlobalCas::open(&root)?;

    match sub {
        "stats" => {
            let scan_vite = args.iter().any(|a| a == "--scan-vite");
            let st = cas.stats(if scan_vite { Some(&root) } else { None });
            if as_json {
                println!("{}", serde_json::to_string_pretty(&st)?);
            } else {
                println!(
                    "[xm-loom cas] 目录 {} | 对象 {} / 快照 {} | 总占用 {:.2} MB{}",
                    st.root_dir,
                    st.object_count,
                    st.snapshot_count,
                    st.total_bytes as f64 / 1024.0 / 1024.0,
                    if scan_vite {
                        format!(
                            " | 历史孤岛 .vite: {} 个 ({:.2} MB)",
                            st.legacy_vite_dirs,
                            st.legacy_vite_bytes as f64 / 1024.0 / 1024.0
                        )
                    } else {
                        String::new()
                    }
                );
            }
            Ok(())
        }
        "prune" => {
            let max_mb = flag_value(args, "--max-mb")
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(2048);
            let stale_days = flag_value(args, "--stale-days")
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(30);
            let rep = cas.prune(max_mb, stale_days)?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&rep)?);
            } else {
                println!(
                    "[xm-loom cas prune] 清理 {} 文件 | 释放 {:.2} MB ({:.2} MB -> {:.2} MB)",
                    rep.removed_files,
                    rep.reclaimed_bytes as f64 / 1024.0 / 1024.0,
                    rep.before_bytes as f64 / 1024.0 / 1024.0,
                    rep.after_bytes as f64 / 1024.0 / 1024.0,
                );
            }
            Ok(())
        }
        other => bail!("未知 cas 子命令: {other}（支持 stats | prune）"),
    }
}
