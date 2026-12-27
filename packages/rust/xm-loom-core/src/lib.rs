//! `xm-loom-core` — 天梭（Loom）纯 Rust AI 原生前端构建、开发、库打包、测试编织与验证核心引擎

pub mod aliases;
pub mod bundler;
pub mod cas;
pub mod config;
pub mod daemon;
pub mod daemon_client;
pub mod dev_bundler;
pub mod dev_cache;
pub mod dev_html;
pub mod dev_http;
pub mod dev_proxy;
pub mod dev_proxy_ext;
pub mod dev_scan;
pub mod dev_server;
pub mod dev_ws_proxy;
pub mod eco_snap_boot;
pub mod env_normalize;
pub mod glob_expand;
pub mod html;
pub mod icons;
pub mod impact;
pub mod lib_bundler;
pub mod loom_cfg;
pub mod mcp;
pub mod plugin;
pub mod plugin_load;
pub mod portal_hooks;
pub mod registry;
pub mod security;
pub mod spatial_boot;
pub mod test_bundler;
pub mod test_mock;
pub mod test_mock_scan;
pub mod vfs_check;

pub use aliases::AliasTable;
pub use bundler::{build_product_sync, BuildReport, BundlerBackend, RolldownBackend};
pub use cas::{CasPruneReport, CasStats, GlobalCas};
pub use config::LoomBuildConfig;
pub use daemon::run_workspace_daemon;
pub use daemon_client::{
    current_process_rss_bytes, ensure_daemon_running, resolve_daemon_port, DaemonHealth,
    DaemonStatus, MountRequest, MountResponse, UnmountRequest, DEFAULT_DAEMON_PORT,
};
pub use dev_bundler::{compile_dev_full, compile_dev_incremental, DevBundleSnapshot, DevCompileStats};
pub use dev_cache::{SharedPoolMetrics, WorkspaceSharedPool};
pub use dev_scan::compute_workspace_packages_stamp;
pub use dev_server::{mount_dev_server, MountedDevServer, MountedProductSummary};
pub use impact::{query_workspace_impact, ImpactReport};
pub use lib_bundler::{build_lib_sync, LibAliasRule, LibBuildConfig, LibBuildReport};
pub use loom_cfg::{ExtraProxyRule, LoomProductJsonConfig};
pub use mcp::run_stdio_mcp_server;
pub use test_bundler::compile_test_file_sync;
pub use vfs_check::{
    inspect_single_source, run_overlay_check, CheckReport, LoomDiagnostic, OverlayVfs, VirtualPatch,
};
