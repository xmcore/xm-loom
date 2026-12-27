//! 独立透明工具子窗引导占位模块（开源版保持无副作用关闭态）

use crate::config::LoomBuildConfig;
use crate::dev_cache::{VendorBundleRecord, WorkspaceSharedPool};
use anyhow::Result;
use std::sync::Arc;

pub const DEV_ECO_SNAP_JS_PATH: &str = "__loom/subwindow/boot.js";
pub const DEV_ECO_SNAP_CSS_PATH: &str = "__loom/subwindow/style.css";

#[derive(Debug, Clone)]
pub struct ProdEcoSnapAssets {
    pub entry_js: String,
    pub css_file: String,
}

pub fn has_eco_snap_boot_source(_cfg: &LoomBuildConfig) -> bool {
    false
}

pub fn is_eco_snap_query(_product_key: &str, _query: &str) -> bool {
    false
}

pub async fn ensure_dev_eco_snap_bundle(
    _cfg: &LoomBuildConfig,
    _pool: &Arc<WorkspaceSharedPool>,
    _packages_stamp: &str,
) -> Result<Option<Arc<VendorBundleRecord>>> {
    Ok(None)
}

pub fn assemble_dev_eco_snap_html(_cfg: &LoomBuildConfig, _port: u16) -> String {
    String::new()
}

pub async fn build_prod_eco_snap_bundle(
    _cfg: &LoomBuildConfig,
) -> Result<Option<ProdEcoSnapAssets>> {
    Ok(None)
}
