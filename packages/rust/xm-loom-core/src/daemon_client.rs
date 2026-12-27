//! 全仓共享 Daemon 通信协议类型、后台零黑框拉起客户端与进程 RSS 探针

use crate::cas::CasStats;
use crate::dev_cache::SharedPoolMetrics;
use crate::dev_server::MountedProductSummary;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::Duration;

pub const DEFAULT_DAEMON_PORT: u16 = 43900;

pub fn resolve_daemon_port(explicit: Option<u16>) -> u16 {
    explicit
        .or_else(|| {
            std::env::var("XM_LOOM_DAEMON_PORT")
                .ok()
                .and_then(|s| s.parse::<u16>().ok())
        })
        .unwrap_or(DEFAULT_DAEMON_PORT)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaemonHealth {
    pub ok: bool,
    pub pid: u32,
    pub daemon_port: u16,
    pub monorepo_root: String,
    pub uptime_ms: u128,
    pub rss_bytes: u64,
    pub mounted_count: usize,
    #[serde(default)]
    pub exe_stamp: String,
}

/// 当前 `xm-loom` 可执行文件版本指纹（文件字节大小 + 修改时间纳秒戳），
/// 用于识别后台常驻旧版 Daemon 并在引擎升级后自动优雅重启切换。
pub fn current_exe_stamp() -> String {
    let Ok(exe) = std::env::current_exe() else {
        return String::new();
    };
    let Ok(meta) = std::fs::metadata(exe) else {
        return String::new();
    };
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{}:{mtime}", meta.len())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaemonStatus {
    pub health: DaemonHealth,
    pub pool: SharedPoolMetrics,
    pub cas: CasStats,
    pub products: Vec<MountedProductSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MountRequest {
    pub product_dir: String,
    pub product_key: Option<String>,
    pub port: Option<u16>,
    pub is_tauri: bool,
    pub kill_port: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MountResponse {
    pub ok: bool,
    pub reused: bool,
    pub summary: MountedProductSummary,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnmountRequest {
    pub product_key: String,
}

/// 探测或以零黑框 detached 模式拉起全仓唯一共享 Daemon（检测到二进制更新时自动热切重启旧版）
pub async fn ensure_daemon_running(monorepo_root: &Path, daemon_port: u16) -> Result<DaemonHealth> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(2))
        .build()?;
    let url = format!("http://127.0.0.1:{daemon_port}/__daemon/health");
    let expected_stamp = current_exe_stamp();
    let mut previous_mounts: Vec<MountRequest> = Vec::new();
    if let Ok(resp) = client.get(&url).send().await {
        if let Ok(h) = resp.json::<DaemonHealth>().await {
            if h.ok && !expected_stamp.is_empty() && h.exe_stamp == expected_stamp {
                return Ok(h);
            }
            if h.ok {
                // 无损热切：升级重启旧 Daemon 前先快照所有已挂载产品，避免牵连其他正在运行的产品
                if h.mounted_count > 0 {
                    let status_url = format!("http://127.0.0.1:{daemon_port}/__daemon/status");
                    if let Ok(st_resp) = client.get(&status_url).send().await {
                        if let Ok(st) = st_resp.json::<DaemonStatus>().await {
                            previous_mounts = st
                                .products
                                .into_iter()
                                .map(|p| MountRequest {
                                    product_dir: p.product_dir,
                                    product_key: Some(p.product_key),
                                    port: Some(p.port),
                                    is_tauri: false,
                                    kill_port: false,
                                })
                                .collect();
                        }
                    }
                }
                let shutdown_url = format!("http://127.0.0.1:{daemon_port}/__daemon/shutdown");
                let _ = client.post(&shutdown_url).send().await;
                for _ in 0..20 {
                    tokio::time::sleep(Duration::from_millis(60)).await;
                    if client.get(&url).send().await.is_err() {
                        break;
                    }
                }
            }
        }
    }

    let exe = std::env::current_exe()?;
    let mut cmd = std::process::Command::new(exe);
    cmd.args([
        "daemon",
        "start",
        "--port",
        &daemon_port.to_string(),
        "--root",
        &monorepo_root.to_string_lossy(),
    ]);
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        cmd.creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);
    }
    let _ = cmd.spawn()?;

    for _ in 0..40 {
        tokio::time::sleep(Duration::from_millis(75)).await;
        if let Ok(resp) = client.get(&url).send().await {
            if let Ok(h) = resp.json::<DaemonHealth>().await {
                if h.ok {
                    // 若本次是热切升级重启，自动恢复此前挂载的其他产品
                    if !previous_mounts.is_empty() {
                        let mount_client = reqwest::Client::builder()
                            .timeout(Duration::from_secs(60))
                            .build()?;
                        let mount_url = format!("http://127.0.0.1:{daemon_port}/__daemon/mount");
                        for m in previous_mounts {
                            let _ = mount_client.post(&mount_url).json(&m).send().await;
                        }
                    }
                    return Ok(h);
                }
            }
        }
    }
    anyhow::bail!("等待全仓共享 Daemon (127.0.0.1:{daemon_port}) 启动超时")
}

/// 零外部 crate 精准读取当前进程 WorkingSet RSS（字节）
pub fn current_process_rss_bytes() -> u64 {
    #[cfg(windows)]
    {
        #[repr(C)]
        #[derive(Default)]
        struct ProcessMemoryCounters {
            cb: u32,
            page_fault_count: u32,
            peak_working_set_size: usize,
            working_set_size: usize,
            quota_peak_paged_pool_usage: usize,
            quota_paged_pool_usage: usize,
            quota_peak_non_paged_pool_usage: usize,
            quota_non_paged_pool_usage: usize,
            pagefile_usage: usize,
            peak_pagefile_usage: usize,
        }
        extern "system" {
            fn GetCurrentProcess() -> *mut core::ffi::c_void;
            fn K32GetProcessMemoryInfo(
                process: *mut core::ffi::c_void,
                ppsmem_counters: *mut ProcessMemoryCounters,
                cb: u32,
            ) -> i32;
        }
        let mut counters = ProcessMemoryCounters {
            cb: std::mem::size_of::<ProcessMemoryCounters>() as u32,
            ..Default::default()
        };
        let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) };
        if ok != 0 {
            return counters.working_set_size as u64;
        }
        0
    }
    #[cfg(not(windows))]
    {
        0
    }
}
