//! 工作区环境配置与后端代理路由解析工具（`.env` / `loom.config.json` / 端口偏移）

use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::OnceLock;

/// 单个本地后端代理路由配置
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackendServiceRoute {
    pub service_key: String,
    pub prefix: String,
    pub local_port: u16,
}

pub fn parse_dotenv_file(path: &Path) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let Ok(raw) = fs::read_to_string(path) else { return map };
    let body = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    for line in body.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = t.split_once('=') {
            let key = k.trim();
            let mut val = v.trim();
            if ((val.starts_with('"') && val.ends_with('"'))
                || (val.starts_with('\'') && val.ends_with('\'')))
                && val.len() >= 2
            {
                val = &val[1..val.len() - 1];
            }
            if !key.is_empty() {
                map.insert(key.to_string(), val.to_string());
            }
        }
    }
    map
}

pub fn resolve_product_version(product_dir: &Path) -> String {
    for rel in [
        "src-tauri/tauri.product.json",
        "../src-tauri/tauri.product.json",
        "package.json",
        "../package.json",
    ] {
        if let Some(v) = read_pkg_version(&product_dir.join(rel)) {
            return v;
        }
    }
    "0.1.0".to_string()
}

pub fn read_pkg_version(path: &Path) -> Option<String> {
    let raw = fs::read_to_string(path).ok()?;
    let val = serde_json::from_str::<serde_json::Value>(&raw).ok()?;
    val.get("version")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub fn apply_dev_port_shift(port: u16) -> u16 {
    let Ok(raw) = std::env::var("XM_DEV_PORT_MAP") else { return port };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else { return port };
    val.get(port.to_string())
        .and_then(|v| v.as_u64())
        .and_then(|p| u16::try_from(p).ok())
        .unwrap_or(port)
}

/// 可选工作区端口注册表查找（开源版优先使用 `loom.config.json` 的 `port` 字段）
pub fn lookup_registry_port(_monorepo_root: &Path, _product_key: &str) -> Option<u16> {
    None
}

/// 可选工作区元数据字段查找（开源版默认由项目自身配置提供）
pub fn lookup_registry_field(
    _monorepo_root: &Path,
    _product_key: &str,
    _field: &str,
) -> Option<String> {
    None
}

/// 从工作区 `packages/toolchain/loom-config/src/registries.ts` 与项目 `loom.config.json` 解析本地后端代理路由
pub fn resolve_backend_proxy_routes(
    monorepo_root: &Path,
    product_dir: &Path,
    product_key: &str,
) -> Vec<BackendServiceRoute> {
    let reg_path = monorepo_root.join("packages/toolchain/loom-config/src/registries.ts");
    let Ok(raw) = fs::read_to_string(&reg_path) else {
        return Vec::new();
    };

    static SVC_RE: OnceLock<Regex> = OnceLock::new();
    let svc_re = SVC_RE.get_or_init(|| {
        Regex::new(r#"'([\w-]+)'\s*:\s*\{\s*port\s*:\s*(\d+)\s*,\s*prefixes\s*:\s*\[([^\]]+)\]"#)
            .unwrap()
    });
    static QUOTED_RE: OnceLock<Regex> = OnceLock::new();
    let quoted_re = QUOTED_RE.get_or_init(|| Regex::new(r#"['"]([^'"]+)['"]"#).unwrap());

    let mut svc_map: BTreeMap<String, (u16, Vec<String>)> = BTreeMap::new();
    for cap in svc_re.captures_iter(&raw) {
        let key = cap[1].to_string();
        let Ok(port) = cap[2].parse::<u16>() else { continue };
        let prefixes: Vec<String> = quoted_re
            .captures_iter(&cap[3])
            .map(|c| c[1].to_string())
            .collect();
        svc_map.insert(key, (port, prefixes));
    }

    let mut active_deps: Vec<String> = Vec::new();
    if svc_map.contains_key(product_key) {
        active_deps.push(product_key.to_string());
    }

    let loom_cfg = crate::loom_cfg::LoomProductJsonConfig::load(product_dir);
    for dep in loom_cfg.backend_deps {
        if !active_deps.iter().any(|d| d == &dep) {
            active_deps.push(dep);
        }
    }

    let mut routes = Vec::new();
    for dep in active_deps {
        if let Some((port, prefixes)) = svc_map.get(&dep) {
            let shifted = apply_dev_port_shift(*port);
            for prefix in prefixes {
                routes.push(BackendServiceRoute {
                    service_key: dep.clone(),
                    prefix: prefix.clone(),
                    local_port: shifted,
                });
            }
        }
    }
    routes.sort_by(|a, b| b.prefix.len().cmp(&a.prefix.len()));
    routes
}

/// 前端可安全透传的环境变量白名单：
/// 严禁把签名私钥或宿主敏感凭据注入前端 `window.__LOOM_ENV__` / JS Bundle。
pub fn is_safe_client_env_key(k: &str) -> bool {
    if k.starts_with("VITE_") {
        return !k.contains("PRIVATE_KEY") && !k.contains("SECRET_KEY");
    }
    k.starts_with("TAURI_ENV_") || k == "TAURI_PLATFORM"
}

#[cfg(test)]
mod tests {
    use super::is_safe_client_env_key;

    #[test]
    fn filters_tauri_signing_secrets_and_allows_safe_client_env() {
        assert!(is_safe_client_env_key("VITE_APP_KEY"));
        assert!(is_safe_client_env_key("TAURI_ENV_PLATFORM"));
        assert!(is_safe_client_env_key("TAURI_PLATFORM"));
        assert!(!is_safe_client_env_key("TAURI_SIGNING_PRIVATE_KEY"));
        assert!(!is_safe_client_env_key("TAURI_SIGNING_PRIVATE_KEY_PASSWORD"));
        assert!(!is_safe_client_env_key("TAURI_CONFIG"));
        assert!(!is_safe_client_env_key("TAURI_UPDATER_PLUGIN_CONFIG"));
        assert!(!is_safe_client_env_key("VITE_SOME_PRIVATE_KEY"));
    }
}
