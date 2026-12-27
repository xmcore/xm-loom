//! 产品声明式配置 `loom.config.json`（零 Vite 配置文件替代方案）
//!
//! 绝大多数标准产品无需任何配置文件（零配置裸跑）；仅含专属反代、额外 Define、
//! 自定义别名或门户/移动控制台钩子的少数产品在目录放置极简 `loom.config.json`。

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtraProxyRule {
    pub target: String,
    #[serde(default)]
    pub rewrite_prefix: Option<String>,
    #[serde(default)]
    pub replace_with: Option<String>,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default)]
    pub follow_redirects: Option<bool>,
    #[serde(default)]
    pub fallback_status: Option<u16>,
    #[serde(default)]
    pub fallback_content_type: Option<String>,
    #[serde(default)]
    pub fallback_body: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoomProductJsonConfig {
    #[serde(default)]
    pub product_key: Option<String>,
    #[serde(default)]
    pub base: Option<String>,
    #[serde(default)]
    pub port: Option<u16>,
    #[serde(default)]
    pub backend_deps: Vec<String>,
    #[serde(default)]
    pub extra_define: BTreeMap<String, String>,
    #[serde(default)]
    pub extra_alias: BTreeMap<String, String>,
    #[serde(default)]
    pub extra_proxy: BTreeMap<String, ExtraProxyRule>,
    #[serde(default)]
    pub inject_splash: Option<bool>,
    #[serde(default)]
    pub disable_code_protection: bool,
    #[serde(default)]
    pub portal_asset_inject: bool,
    #[serde(default)]
    pub remote_mobile_control: bool,
}

impl LoomProductJsonConfig {
    /// 读取 `<product_dir>/loom.config.json`；不存在则返回默认空配置
    pub fn load(product_dir: &Path) -> Self {
        let p = product_dir.join("loom.config.json");
        let Ok(raw) = fs::read_to_string(&p) else {
            return Self::default();
        };
        serde_json::from_str::<Self>(&raw).unwrap_or_default()
    }
}
