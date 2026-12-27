//! 天梭构建配置、工作区路径发现与环境变量分级合并

use crate::aliases::AliasTable;
use crate::loom_cfg::LoomProductJsonConfig;
use crate::registry::{
    apply_dev_port_shift, is_safe_client_env_key, lookup_registry_field, lookup_registry_port,
    parse_dotenv_file, read_pkg_version, resolve_product_version,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// 构建运行配置（零配置直驱，支持可选 `loom.config.json`）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoomBuildConfig {
    pub product_key: String,
    pub product_dir: PathBuf,
    pub monorepo_root: PathBuf,
    pub out_dir: PathBuf,
    pub base: String,
    pub enable_security: bool,
    pub is_tauri_build: bool,
    pub is_tauri_project: bool,
    pub inject_splash: bool,
    pub extra_defines: BTreeMap<String, String>,
    pub json_cfg: LoomProductJsonConfig,
}

impl LoomBuildConfig {
    /// 从项目目录自动推导构建配置；无 monorepo 结构时优雅降级以当前项目目录为工作区根
    pub fn discover(
        product_dir: PathBuf,
        monorepo_root: Option<PathBuf>,
        product_key: Option<String>,
        base_override: Option<String>,
        enable_security: bool,
        is_tauri_build: bool,
    ) -> anyhow::Result<Self> {
        let product_dir = strip_win_verbatim(fs::canonicalize(&product_dir).unwrap_or(product_dir));
        let monorepo_root = match monorepo_root {
            Some(r) => strip_win_verbatim(fs::canonicalize(&r).unwrap_or(r)),
            None => find_monorepo_root(&product_dir).unwrap_or_else(|| product_dir.clone()),
        };
        let json_cfg = LoomProductJsonConfig::load(&product_dir);
        let product_key = product_key
            .or_else(|| json_cfg.product_key.clone())
            .unwrap_or_else(|| infer_product_key(&product_dir));
        let is_tauri_project =
            product_dir.join("src-tauri").exists() || product_dir.join("../src-tauri").exists();
        let base_raw = base_override
            .or_else(|| json_cfg.base.clone())
            .unwrap_or_else(|| "/".to_string());
        let base = normalize_base(&base_raw);
        let out_dir = product_dir.join("dist");
        let effective_security = enable_security && !json_cfg.disable_code_protection;

        Ok(Self {
            product_key,
            product_dir,
            monorepo_root,
            out_dir,
            base,
            enable_security: effective_security,
            is_tauri_build,
            is_tauri_project,
            inject_splash: json_cfg.inject_splash.unwrap_or(false),
            extra_defines: json_cfg.extra_define.clone(),
            json_cfg,
        })
    }

    pub fn needs_tauri_mock(&self) -> bool {
        !self.is_tauri_project || !self.is_tauri_build
    }

    pub fn packages_frontend_dir(&self) -> PathBuf {
        self.monorepo_root.join("packages").join("frontend")
    }

    pub fn tauri_mock_path(&self) -> PathBuf {
        self.monorepo_root
            .join("packages/toolchain/loom-config/src/tauri-mock.ts")
    }

    pub fn build_alias_rules(&self) -> AliasTable {
        AliasTable::build(&self.packages_frontend_dir(), &self.product_dir)
            .with_extra_aliases(&self.product_dir, &self.json_cfg.extra_alias)
    }

    /// 收集 `.env.global` -> 根 `.env` -> 项目 `.env` 环境变量并组装编译期 Define 表（默认生产态）
    pub fn build_define_map(&self) -> BTreeMap<String, String> {
        self.build_define_map_with_mode(false, None)
    }

    /// 区分开发态（`is_dev = true`）与生产态的编译期 Define 表
    pub fn build_define_map_with_mode(
        &self,
        is_dev: bool,
        dev_port: Option<u16>,
    ) -> BTreeMap<String, String> {
        let mode_str = if is_dev { "development" } else { "production" };
        let env_obj = self.build_env_json_object(is_dev, dev_port);
        let mut defines = BTreeMap::new();
        for (k, v) in &env_obj {
            if k.starts_with("VITE_") || k.starts_with("TAURI_") {
                defines.insert(format!("import.meta.env.{k}"), v.to_string());
            }
        }
        defines.insert("import.meta.env.MODE".into(), format!("\"{mode_str}\""));
        defines.insert(
            "import.meta.env.BASE_URL".into(),
            serde_json::to_string(&self.base).unwrap_or_else(|_| "\"/\"".into()),
        );
        defines.insert("import.meta.env.DEV".into(), is_dev.to_string());
        defines.insert("import.meta.env.PROD".into(), (!is_dev).to_string());
        defines.insert("import.meta.env.SSR".into(), "false".into());
        defines.insert("__XM_VITE_SERVE__".into(), is_dev.to_string());
        defines.insert("process.env.STRICT_READ_UNTRACKED".into(), "false".into());
        defines.insert("process.env.SOLID_STRICT_READ_UNTRACKED".into(), "false".into());
        defines.insert("process.env.NODE_ENV".into(), format!("\"{mode_str}\""));
        defines.insert(
            "import.meta.env".into(),
            serde_json::Value::Object(env_obj).to_string(),
        );
        for (k, v) in &self.extra_defines {
            defines.insert(k.clone(), v.clone());
        }
        defines
    }

    /// 构造供跨应用共享 Vendor 使用的动态环境 Define 表（通过 `globalThis.__LOOM_ENV__` 隔离各应用变量）
    pub fn build_shared_dev_vendor_defines(&self) -> BTreeMap<String, String> {
        let mut defines = BTreeMap::new();
        defines.insert("import.meta.env.MODE".into(), "\"development\"".into());
        defines.insert("import.meta.env.BASE_URL".into(), "\"/\"".into());
        defines.insert("import.meta.env.DEV".into(), "true".into());
        defines.insert("import.meta.env.PROD".into(), "false".into());
        defines.insert("import.meta.env.SSR".into(), "false".into());
        defines.insert("__XM_VITE_SERVE__".into(), "true".into());
        defines.insert("process.env.STRICT_READ_UNTRACKED".into(), "false".into());
        defines.insert("process.env.SOLID_STRICT_READ_UNTRACKED".into(), "false".into());
        defines.insert("process.env.NODE_ENV".into(), "\"development\"".into());
        defines.insert("import.meta.env".into(), "globalThis.__LOOM_ENV__".into());
        defines
    }

    /// 构造运行时环境变量对象（供 Dev HTML 注入 `window.__LOOM_ENV__`）
    pub fn build_env_json_object(
        &self,
        is_dev: bool,
        dev_port: Option<u16>,
    ) -> serde_json::Map<String, serde_json::Value> {
        let mode_str = if is_dev { "development" } else { "production" };
        let env_mode_file = if is_dev { ".env.development" } else { ".env.production" };
        let mut merged = BTreeMap::new();
        for p in [
            self.monorepo_root.join(".env.global"),
            self.monorepo_root.join(".env"),
            self.monorepo_root.join(env_mode_file),
            self.product_dir.join(".env"),
            self.product_dir.join(env_mode_file),
        ] {
            for (k, v) in parse_dotenv_file(&p) {
                merged.insert(k, v);
            }
        }
        for (k, v) in std::env::vars() {
            if is_safe_client_env_key(&k) {
                merged.insert(k, v);
            }
        }

        let app_version = resolve_product_version(&self.product_dir);
        let ui_version = read_pkg_version(&self.packages_frontend_dir().join("ui/package.json"))
            .unwrap_or_else(|| "1.0.0".to_string());
        let tauri_plat = std::env::var("TAURI_ENV_PLATFORM")
            .or_else(|_| std::env::var("TAURI_PLATFORM"))
            .unwrap_or_default();

        merged.insert("VITE_XM_PRODUCT_KEY".into(), self.product_key.clone());
        merged.insert("VITE_APP_KEY".into(), self.product_key.clone());
        merged.entry("VITE_APP_VERSION".into()).or_insert(app_version);
        merged.insert("VITE_XM_UI_VERSION".into(), ui_version);
        merged.insert("TAURI_ENV_PLATFORM".into(), tauri_plat.clone());
        merged.insert("TAURI_PLATFORM".into(), tauri_plat);
        merged
            .entry("VITE_BUNDLE_RUNTIME_MEDIA".into())
            .or_insert_with(|| "0".to_string());
        if let Some(p) = dev_port {
            merged.insert(
                "VITE_TAURI_DEV_VITE_ORIGIN".into(),
                format!("http://localhost:{p}"),
            );
        }

        let mut env_obj = serde_json::Map::new();
        env_obj.insert("MODE".into(), serde_json::Value::String(mode_str.into()));
        env_obj.insert("BASE_URL".into(), serde_json::Value::String(self.base.clone()));
        env_obj.insert("DEV".into(), serde_json::Value::Bool(is_dev));
        env_obj.insert("PROD".into(), serde_json::Value::Bool(!is_dev));
        env_obj.insert("SSR".into(), serde_json::Value::Bool(false));
        for (k, v) in merged {
            if is_safe_client_env_key(&k) {
                env_obj.insert(k, serde_json::Value::String(v));
            }
        }
        env_obj
    }

    /// 推导开发服务端口：显式参数 -> `loom.config.json` -> 默认端口 40199 + `XM_DEV_PORT_MAP` 偏移
    pub fn resolve_dev_port(&self, explicit_port: Option<u16>) -> u16 {
        let base_port = explicit_port
            .or(self.json_cfg.port)
            .or_else(|| lookup_registry_port(&self.monorepo_root, &self.product_key))
            .unwrap_or(40199);
        apply_dev_port_shift(base_port)
    }

    /// 读取主题品牌色（默认天梭炽熔赤橙 `#EA580C`）
    pub fn resolve_brand_color(&self) -> String {
        lookup_registry_field(&self.monorepo_root, &self.product_key, "color")
            .unwrap_or_else(|| "#EA580C".to_string())
    }

    /// 读取应用版本号
    pub fn resolve_app_version(&self) -> String {
        resolve_product_version(&self.product_dir)
    }

    pub fn read_product_deps(&self) -> Vec<String> {
        let Ok(raw) = fs::read_to_string(self.product_dir.join("package.json")) else {
            return Vec::new();
        };
        let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for section in ["dependencies", "devDependencies"] {
            if let Some(obj) = val.get(section).and_then(|v| v.as_object()) {
                out.extend(obj.keys().cloned());
            }
        }
        out
    }
}

fn strip_win_verbatim(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        p
    }
}

fn find_monorepo_root(start: &Path) -> Option<PathBuf> {
    let mut cur = start;
    for _ in 0..8 {
        if cur.join("packages/frontend").is_dir() && cur.join("Cargo.toml").is_file() {
            return Some(cur.to_path_buf());
        }
        cur = cur.parent()?;
    }
    None
}

fn infer_product_key(dir: &Path) -> String {
    let name = dir.file_name().and_then(|s| s.to_str()).unwrap_or("app");
    if name == "frontend" {
        return dir
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .unwrap_or("app")
            .to_string();
    }
    name.to_string()
}

fn normalize_base(base: &str) -> String {
    let trimmed = base.trim();
    if trimmed.is_empty() || trimmed == "/" {
        return "/".to_string();
    }
    let mut s = trimmed.to_string();
    if !s.ends_with('/') {
        s.push('/');
    }
    s
}
