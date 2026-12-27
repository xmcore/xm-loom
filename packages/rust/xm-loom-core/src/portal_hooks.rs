//! HTML 扩展钩子占位模块（开源版默认透传，保持零内部产品耦合）

use crate::config::LoomBuildConfig;

/// 构建或开发前的静态清单扩展点（开源版默认空操作）
pub fn sync_portal_screenshot_manifest(_cfg: &LoomBuildConfig) {}

/// HTML 装配后的转换扩展点（开源版默认原样返回）
pub fn apply_product_html_hooks(_cfg: &LoomBuildConfig, html: String) -> String {
    html
}
