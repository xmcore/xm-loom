//! 全生态桌面空间叠加层（`spatial-desktop-overlay`）独立分流引导与透明子窗判定器（≤ 300 行）
//!
//! 补齐切流天梭引擎后缺失的 `spatialOverlay=1` 入口短路分流门：
//! - 未声明 `<meta name="xm-spatial-overlay" content="custom" />` 的 150+ 产品，
//!   全虚拟桌面叠加层直接短路加载共享 `@xm/shell` `claimDesktopShellBoot()`，彻底杜绝主界面背景铺满所有屏幕；
//! - 已声明 `custom` 或其他透明工具子窗（`window=overlay`/`hud`/`nosplash=1`）自动免除白底与启动骨架屏。

use crate::config::LoomBuildConfig;
use crate::dev_cache::{VendorBundleRecord, WorkspaceSharedPool};
use crate::dev_scan::{guess_mime, make_dev_bundler_options, output_to_bytes};
use crate::icons::compile_icons_css;
use crate::plugin::{BuildRuntimeState, LoomUnifiedPlugin};
use crate::plugin_load::SPATIAL_BOOT_ENTRY_ID;
use anyhow::Result;
use rolldown::{
    AssetFilenamesOutputOption, BundlerBuilder, BundlerOptions, ChunkFilenamesOutputOption,
    InputItem, LegalComments, ModuleType, OutputFormat, Platform, RawMinifyOptions, ResolveOptions,
};
use rolldown_common::Output;
use rolldown_plugin::Plugin;
use rolldown_utils::indexmap::FxIndexMap;
use rustc_hash::FxHashMap;
use std::collections::BTreeMap;
use std::fs;
use std::sync::Arc;
use xm_css_core::{merge_and_order_css, BASE_RESET_CSS};

pub const DEV_SPATIAL_JS_PATH: &str = "__loom/spatial/boot.js";
pub const DEV_SPATIAL_CSS_PATH: &str = "__loom/spatial/style.css";

#[derive(Debug, Clone)]
pub struct ProdSpatialBootAssets {
    pub entry_js: String,
    pub css_file: String,
}

/// 判断产品 `index.html` 是否显式声明了自定义空间叠加层（`xm-spatial-overlay=custom`）
pub fn has_custom_spatial_overlay_meta(cfg: &LoomBuildConfig) -> bool {
    let Ok(html) = fs::read_to_string(cfg.product_dir.join("index.html")) else {
        return false;
    };
    let lower = html.to_ascii_lowercase();
    (lower.contains("name=\"xm-spatial-overlay\"") || lower.contains("name='xm-spatial-overlay'"))
        && (lower.contains("content=\"custom\"") || lower.contains("content='custom'"))
}

/// 判断当前产品是否应启用公共 `@xm/shell` 空间叠加层短路分流门
pub fn has_spatial_boot_source(cfg: &LoomBuildConfig) -> bool {
    let claim_file = cfg.packages_frontend_dir().join("shell/src/spatialClaim.tsx");
    claim_file.is_file() && !has_custom_spatial_overlay_meta(cfg)
}

/// 判断请求是否命中通用桌面空间叠加层（排除四季桌景分屏 `seasonPane=1`）
pub fn is_spatial_overlay_request(path: &str, query: &str) -> bool {
    if query.contains("seasonPane=1") {
        return false;
    }
    query.contains("spatialOverlay=1") || path.contains("desktop-overlay")
}

/// 判断请求是否属于任意透明悬浮/工具子窗（开发态严禁注入纯白底与 `#xm-static-splash`）
pub fn is_transparent_subwindow_request(path: &str, query: &str) -> bool {
    if path.contains("desktop-overlay") || path.contains("desktop-lyric") {
        return true;
    }
    if query.is_empty() {
        return false;
    }
    for pair in query.split('&') {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        match k {
            "spatialOverlay" | "seasonPane" | "nosplash" | "xm_eco_snap_overlay"
            | "xm_eco_rec_bar" | "transparent"
                if v == "1" =>
            {
                return true;
            }
            "window" | "pin" if !v.trim().is_empty() => return true,
            _ => {}
        }
    }
    query.contains("desktop-lyric")
}

/// 开发态按需编织并跨全仓共享空间叠加层轻量包（命中内存/CAS 后 0ms 复用）
pub async fn ensure_dev_spatial_boot_bundle(
    cfg: &LoomBuildConfig,
    pool: &Arc<WorkspaceSharedPool>,
    packages_stamp: &str,
) -> Result<Option<Arc<VendorBundleRecord>>> {
    if !has_spatial_boot_source(cfg) {
        return Ok(None);
    }
    let mut h = blake3::Hasher::new();
    h.update(b"loom-spatial-boot-dev-v1:");
    h.update(if cfg.needs_tauri_mock() { b"mock1:" } else { b"mock0:" });
    h.update(packages_stamp.as_bytes());
    let fp = format!("spatial-boot-{}", &h.finalize().to_hex()[..16]);
    if let Some(hit) = pool.get_vendor_bundle(&fp) {
        return Ok(Some(hit));
    }

    let mut dev_cfg = cfg.clone();
    dev_cfg.enable_security = false;
    dev_cfg.base = "/".to_string();

    let state = Arc::new(BuildRuntimeState::default());
    let plugin = LoomUnifiedPlugin::new_with_dev(
        dev_cfg.clone(),
        Arc::clone(&state),
        Some(Arc::clone(pool)),
        None,
    );
    let options = make_dev_bundler_options(
        &dev_cfg,
        vec![InputItem { name: Some("boot".into()), import: SPATIAL_BOOT_ENTRY_ID.into() }],
        dev_cfg.build_shared_dev_vendor_defines(),
        DEV_SPATIAL_JS_PATH, "__loom/spatial/c-[hash].js", "__loom/spatial/a-[hash].[ext]",
    );
    let mut bundler = BundlerBuilder::default()
        .with_options(options)
        .with_plugins(vec![LoomUnifiedPlugin::new_shared(plugin)])
        .build()
        .map_err(|e| anyhow::anyhow!("创建空间叠加层开发编织器失败: {e:?}"))?;
    let output = bundler.generate().await.map_err(|e| anyhow::anyhow!("生成空间叠加层开发包失败: {e:?}"))?;
    let _ = bundler.close().await;

    let mut files: BTreeMap<String, (String, String)> = BTreeMap::new();
    for item in output.assets {
        let (fname, bytes) = output_to_bytes(item);
        let hex = pool.intern_blob(bytes, true)?;
        files.insert(fname.clone(), (guess_mime(&fname), hex));
    }
    for (rel, bytes) in state.emitted_assets.lock().unwrap().iter() {
        let hex = pool.intern_blob(bytes.clone(), true)?;
        files.insert(rel.clone(), (guess_mime(rel), hex));
    }
    let css_hex = pool.intern_blob(emit_spatial_css(&state, &dev_cfg).into_bytes(), true)?;
    files.insert(DEV_SPATIAL_CSS_PATH.into(), ("text/css; charset=utf-8".into(), css_hex));

    Ok(Some(pool.put_vendor_bundle(VendorBundleRecord {
        fingerprint: fp, spec_to_url: BTreeMap::new(), files,
        imported_css: String::new(), icons_css: String::new(), utility_css: String::new(), css_icons: Vec::new(),
    })))
}

/// 为开发态空间叠加层直出纯净透明 HTML（零白底、零启动骨架屏、零主界面背景、零业务 HMR 乱刷屏）
pub fn assemble_dev_spatial_boot_html(cfg: &LoomBuildConfig, port: u16) -> String {
    let brand_color = cfg.resolve_brand_color();
    let app_version = cfg.resolve_app_version();
    let env_json = serde_json::Value::Object(cfg.build_env_json_object(true, Some(port))).to_string();
    let ver = serde_json::to_string(&app_version).unwrap_or_else(|_| "\"0.1.0\"".into());
    let key = serde_json::to_string(&cfg.product_key).unwrap_or_else(|_| "\"app\"".into());
    let color = serde_json::to_string(&brand_color).unwrap_or_else(|_| "\"#EA580C\"".into());
    format!(
        r#"<!DOCTYPE html><html lang="zh-CN" class="window-transparent-active"><head>
<meta charset="UTF-8" /><meta name="viewport" content="width=device-width, initial-scale=1.0, viewport-fit=cover" />
<style id="xm-spatial-boot-base">html,body,#root,#app{{margin:0;padding:0;width:100%;height:100%;background:transparent!important;background-color:transparent!important;overflow:hidden}}</style>
<script id="xm-loom-env">window.__LOOM_ENV__={env_json};window.__XM_APP_VERSION__={ver};window.__XM_PRODUCT_KEY__={key};window.__XM_BRAND_COLOR__={color};window.__XM_SPATIAL_OVERLAY__=true;window.__XM_NO_SPLASH__=true;window.__XM_IS_DIALOG__=true;</script>
<link rel="stylesheet" href="/{DEV_SPATIAL_CSS_PATH}">
</head><body><div id="root"></div><script type="module" src="/{DEV_SPATIAL_JS_PATH}"></script></body></html>"#
    )
}

/// 生产态独立编织空间叠加层入口（仅桌面端且非 custom 叠加层产品）
pub async fn build_prod_spatial_boot_bundle(
    cfg: &LoomBuildConfig,
) -> Result<Option<ProdSpatialBootAssets>> {
    if !cfg.is_tauri_project || !has_spatial_boot_source(cfg) {
        return Ok(None);
    }
    let mut sp_cfg = cfg.clone();
    sp_cfg.enable_security = false;
    let state = Arc::new(BuildRuntimeState::default());
    let plugin = LoomUnifiedPlugin::new(sp_cfg.clone(), Arc::clone(&state));
    let mut define = FxIndexMap::default();
    for (k, v) in sp_cfg.build_define_map() {
        define.insert(k, v);
    }
    let mut module_types: FxHashMap<String, ModuleType> = FxHashMap::default();
    for ext in [".png", ".jpg", ".jpeg", ".gif", ".webp", ".svg", ".ico", ".wasm"] {
        module_types.insert(ext.to_string(), ModuleType::Asset);
    }
    module_types.insert(".json".to_string(), ModuleType::Json);

    let options = BundlerOptions {
        input: Some(vec![InputItem { name: Some("spatial-boot".into()), import: SPATIAL_BOOT_ENTRY_ID.into() }]),
        cwd: Some(sp_cfg.product_dir.clone()), dir: Some(sp_cfg.out_dir.to_string_lossy().into()),
        platform: Some(Platform::Browser), format: Some(OutputFormat::Esm),
        minify: Some(RawMinifyOptions::Bool(true)), keep_names: Some(false), legal_comments: Some(LegalComments::None),
        define: Some(define), module_types: Some(module_types),
        entry_filenames: Some(ChunkFilenamesOutputOption::String("assets/spatial-boot-[hash].js".into())),
        chunk_filenames: Some(ChunkFilenamesOutputOption::String("assets/spatial-boot-c-[hash].js".into())),
        asset_filenames: Some(AssetFilenamesOutputOption::String("assets/spatial-boot-a-[hash].[ext]".into())),
        resolve: Some(ResolveOptions {
            extensions: Some(vec![".tsx".into(), ".ts".into(), ".jsx".into(), ".js".into(), ".mjs".into(), ".json".into()]),
            condition_names: Some(vec!["browser".into(), "module".into(), "import".into(), "default".into()]),
            ..Default::default()
        }),
        ..Default::default()
    };

    let mut bundler = BundlerBuilder::default()
        .with_options(options)
        .with_plugins(vec![LoomUnifiedPlugin::new_shared(plugin)])
        .build()
        .map_err(|e| anyhow::anyhow!("创建生产空间叠加层打包器失败: {e:?}"))?;
    let out = bundler
        .write()
        .await
        .map_err(|e| anyhow::anyhow!("生产空间叠加层打包失败: {e:?}"))?;
    let _ = bundler.close().await;

    for (rel_path, bytes) in state.emitted_assets.lock().unwrap().iter() {
        let dst = sp_cfg.out_dir.join(rel_path);
        if let Some(p) = dst.parent() {
            fs::create_dir_all(p)?;
        }
        fs::write(dst, bytes)?;
    }

    let entry_js = out
        .assets
        .iter()
        .find_map(|item| match item {
            Output::Chunk(c) if c.is_entry => Some(c.filename.to_string()),
            _ => None,
        })
        .unwrap_or_default();
    if entry_js.is_empty() {
        return Ok(None);
    }

    let css_text = emit_spatial_css(&state, &sp_cfg);
    let css_hash = &blake3::hash(css_text.as_bytes()).to_hex()[..8];
    let css_rel = format!("assets/spatial-boot-{css_hash}.css");
    let css_abs = sp_cfg.out_dir.join(&css_rel);
    if let Some(p) = css_abs.parent() {
        fs::create_dir_all(p)?;
    }
    fs::write(&css_abs, css_text.as_bytes())?;
    Ok(Some(ProdSpatialBootAssets { entry_js, css_file: css_rel }))
}

fn emit_spatial_css(state: &BuildRuntimeState, cfg: &LoomBuildConfig) -> String {
    let (utility_css, icon_names) = {
        let guard = state.css_collector.lock().unwrap();
        (guard.emit_utility_css(), guard.all_icons())
    };
    let icons_css = compile_icons_css(&icon_names, &cfg.monorepo_root);
    let imported_css = state.imported_css_chunks.lock().unwrap().join("\n");
    let ordered_utils = merge_and_order_css(&[&icons_css, &utility_css]);
    [BASE_RESET_CSS, &imported_css, &ordered_utils]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::{is_spatial_overlay_request, is_transparent_subwindow_request};

    #[test]
    fn identifies_spatial_overlay_and_transparent_subwindow_requests() {
        assert!(is_spatial_overlay_request("/desktop-overlay", "spatialOverlay=1&nosplash=1"));
        assert!(is_spatial_overlay_request("/", "spatialOverlay=1"));
        assert!(!is_spatial_overlay_request("/desktop-overlay", "spatialOverlay=1&seasonPane=1"));
        assert!(is_transparent_subwindow_request("/desktop-overlay", "spatialOverlay=1&seasonPane=1"));
        assert!(is_transparent_subwindow_request("/index.html", "window=overlay"));
        assert!(is_transparent_subwindow_request("/", "nosplash=1"));
        assert!(!is_transparent_subwindow_request("/", ""));
        assert!(!is_transparent_subwindow_request("/console", "tab=home"));
    }
}
