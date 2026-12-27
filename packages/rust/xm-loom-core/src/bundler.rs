//! 天梭打包后端抽象（`BundlerBackend` Trait）与纯 Rust Rolldown 1.6 嵌入式实现

use crate::config::LoomBuildConfig;
use crate::html::{assemble_prod_html, copy_public_dir, emit_product_favicon, extract_html_entry};
use crate::icons::compile_icons_css;
use crate::plugin::{BuildRuntimeState, LoomUnifiedPlugin};
use rolldown::{
    AssetFilenamesOutputOption, BundlerBuilder, BundlerOptions, ChunkFilenamesOutputOption,
    InputItem, LegalComments, ModuleType, OutputFormat, Platform, RawCompressOptions,
    RawMangleOptions, RawMinifyOptions, RawMinifyOptionsDetailed, ResolveOptions,
};
use rolldown_common::Output;
use rolldown_plugin::Plugin;
use rolldown_utils::indexmap::FxIndexMap;
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Instant;
use xm_css_core::{merge_and_order_css, BASE_RESET_CSS};

/// 结构化构建报告（供 CLI、基准测试与 MCP 返回）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuildReport {
    pub ok: bool,
    pub engine: String,
    pub product_key: String,
    pub security_mode: bool,
    pub elapsed_ms: u128,
    pub modules_seen: usize,
    pub qore_transformed: usize,
    pub css_classes_unique: usize,
    pub icons_compiled: usize,
    pub strings_protected: usize,
    pub dist_files: usize,
    pub dist_total_bytes: u64,
    pub dist_js_bytes: u64,
    pub dist_css_bytes: u64,
    pub out_dir: String,
    pub blake3_manifest: String,
}

/// 可插拔底层打包器抽象（保留远期纯 ESM 极简打包器无感替换权）
pub trait BundlerBackend {
    fn backend_name(&self) -> &'static str;
    fn build(&self, cfg: &LoomBuildConfig) -> anyhow::Result<BuildReport>;
}

/// 默认主力后端：进程内静态嵌入纯 Rust `rolldown 1.6` + OXC 并行压缩混淆
pub struct RolldownBackend;

impl BundlerBackend for RolldownBackend {
    fn backend_name(&self) -> &'static str {
        "xm-loom/rolldown-native-1.6"
    }

    fn build(&self, cfg: &LoomBuildConfig) -> anyhow::Result<BuildReport> {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()?;
        rt.block_on(build_async(cfg, self.backend_name()))
    }
}

/// 便捷同步构建入口
pub fn build_product_sync(cfg: &LoomBuildConfig) -> anyhow::Result<BuildReport> {
    RolldownBackend.build(cfg)
}

async fn build_async(cfg: &LoomBuildConfig, engine_name: &str) -> anyhow::Result<BuildReport> {
    let started = Instant::now();
    crate::portal_hooks::sync_portal_screenshot_manifest(cfg);
    let entry_path = extract_html_entry(&cfg.product_dir)?;

    // 清理旧输出目录，确保零陈旧文件残留
    if cfg.out_dir.exists() {
        let _ = fs::remove_dir_all(&cfg.out_dir);
    }
    fs::create_dir_all(&cfg.out_dir)?;

    let state = Arc::new(BuildRuntimeState::default());
    // 同步摄取 index.html 中可能出现的原子类与图标
    if let Ok(html_src) = fs::read_to_string(cfg.product_dir.join("index.html")) {
        if let Ok(mut guard) = state.css_collector.lock() {
            guard.ingest_source("index.html", &html_src);
        }
    }

    let options = create_bundler_options(cfg, &entry_path);
    let plugin = LoomUnifiedPlugin::new(cfg.clone(), Arc::clone(&state));
    let mut bundler = BundlerBuilder::default()
        .with_options(options)
        .with_plugins(vec![LoomUnifiedPlugin::new_shared(plugin)])
        .build()
        .map_err(|e| anyhow::anyhow!("创建天梭打包器失败: {e}"))?;

    let bundle_output = bundler
        .write()
        .await
        .map_err(|e| anyhow::anyhow!("天梭打包执行失败:\n{e}"))?;
    let _ = bundler.close().await;

    // 1. 落盘 `?url` 等挂起资产
    for (rel_path, bytes) in state.emitted_assets.lock().unwrap().iter() {
        let dst = cfg.out_dir.join(rel_path);
        if let Some(p) = dst.parent() {
            fs::create_dir_all(p)?;
        }
        fs::write(dst, bytes)?;
    }

    // 2. 严格层叠：基础 Reset 最底 -> 静态导入 CSS（令牌/组件库/业务样式） -> 按需图标 + 去重排序原子类
    let (utility_css, icon_names, unique_classes) = {
        let guard = state.css_collector.lock().unwrap();
        let (_, unique) = guard.stats();
        (guard.emit_utility_css(), guard.all_icons(), unique)
    };
    let icons_css = compile_icons_css(&icon_names, &cfg.monorepo_root);
    let imported_css = state.imported_css_chunks.lock().unwrap().join("\n");
    let ordered_utils = merge_and_order_css(&[&icons_css, &utility_css]);
    let final_xm_css = if imported_css.is_empty() {
        format!("{BASE_RESET_CSS}\n{ordered_utils}")
    } else {
        format!("{BASE_RESET_CSS}\n{imported_css}\n{ordered_utils}")
    };
    let css_hash = &blake3::hash(final_xm_css.as_bytes()).to_hex()[..8];
    let xm_css_rel = format!("assets/xm-{css_hash}.css");
    let xm_css_abs = cfg.out_dir.join(&xm_css_rel);
    if let Some(p) = xm_css_abs.parent() {
        fs::create_dir_all(p)?;
    }
    fs::write(&xm_css_abs, final_xm_css.as_bytes())?;

    // 3. 收集入口 JS、Rolldown 产出的原生 CSS（如 @xm/tokens/css）与静态资源，完成 HTML 装配
    let mut entry_js = String::new();
    let mut css_files: Vec<String> = Vec::new();
    let mut preload_js: Vec<String> = Vec::new();

    for item in &bundle_output.assets {
        match item {
            Output::Chunk(chunk) => {
                let fname = chunk.filename.to_string();
                if chunk.is_entry && entry_js.is_empty() {
                    entry_js = fname;
                    for imp in &chunk.imports {
                        preload_js.push(imp.to_string());
                    }
                }
            }
            Output::Asset(asset) => {
                let fname = asset.filename.to_string();
                if fname.ends_with(".css") {
                    css_files.push(fname);
                }
            }
        }
    }
    // 令牌等原生导入 CSS 放前，原子实用类与 Reset 在后确保覆盖层级一致
    css_files.push(xm_css_rel);

    if entry_js.is_empty() {
        anyhow::bail!("未能在打包产物中找到入口 JS Chunk");
    }
    let eco_snap = crate::eco_snap_boot::build_prod_eco_snap_bundle(cfg).await?;
    let spatial_boot = crate::spatial_boot::build_prod_spatial_boot_bundle(cfg).await?;
    let html = assemble_prod_html(cfg, &entry_js, &css_files, &preload_js, eco_snap.as_ref(), spatial_boot.as_ref())?;
    fs::write(cfg.out_dir.join("index.html"), html)?;
    let _ = emit_product_favicon(cfg);
    let _ = copy_public_dir(cfg)?;

    let (dist_files, dist_total_bytes, dist_js_bytes, dist_css_bytes, manifest_hash) =
        summarize_dist(&cfg.out_dir);

    Ok(BuildReport {
        ok: true,
        engine: engine_name.to_string(),
        product_key: cfg.product_key.clone(),
        security_mode: cfg.enable_security,
        elapsed_ms: started.elapsed().as_millis(),
        modules_seen: state.modules_seen.load(Ordering::Relaxed),
        qore_transformed: state.qore_transformed.load(Ordering::Relaxed),
        css_classes_unique: unique_classes,
        icons_compiled: icon_names.len(),
        strings_protected: state.strings_protected.load(Ordering::Relaxed),
        dist_files,
        dist_total_bytes,
        dist_js_bytes,
        dist_css_bytes,
        out_dir: cfg.out_dir.to_string_lossy().to_string(),
        blake3_manifest: manifest_hash,
    })
}

fn create_bundler_options(cfg: &LoomBuildConfig, entry_path: &Path) -> BundlerOptions {
    let mut define = FxIndexMap::default();
    for (k, v) in cfg.build_define_map() {
        define.insert(k, v);
    }

    let mut module_types: FxHashMap<String, ModuleType> = FxHashMap::default();
    for ext in [
        ".png", ".jpg", ".jpeg", ".gif", ".webp", ".svg", ".ico", ".woff", ".woff2", ".ttf",
        ".eot", ".wasm", ".glb", ".gltf", ".mp3", ".wav", ".ogg", ".mp4", ".webm",
    ] {
        module_types.insert(ext.to_string(), ModuleType::Asset);
    }
    module_types.insert(".json".to_string(), ModuleType::Json);

    let minify = if cfg.enable_security {
        RawMinifyOptions::Object(Box::new(RawMinifyOptionsDetailed {
            mangle: Some(RawMangleOptions {
                top_level: Some(true),
                ..Default::default()
            }),
            mangle_properties: None,
            compress: Some(RawCompressOptions {
                drop_console: Some(true),
                drop_debugger: Some(true),
                max_iterations: Some(3),
                ..Default::default()
            }),
            remove_whitespace: true,
            ascii_only: true,
            legal_comments: None,
        }))
    } else {
        RawMinifyOptions::Bool(true)
    };

    let (entry_fmt, chunk_fmt, asset_fmt) = if cfg.enable_security {
        ("assets/app-[hash].js", "assets/c-[hash].js", "assets/a-[hash].[ext]")
    } else {
        ("assets/[name]-[hash].js", "assets/[name]-[hash].js", "assets/[name]-[hash].[ext]")
    };
    BundlerOptions {
        input: Some(vec![InputItem { name: Some("index".into()), import: entry_path.to_string_lossy().into() }]),
        cwd: Some(cfg.product_dir.clone()),
        dir: Some(cfg.out_dir.to_string_lossy().into()),
        platform: Some(Platform::Browser), format: Some(OutputFormat::Esm),
        minify: Some(minify), keep_names: Some(false), legal_comments: Some(LegalComments::None),
        define: Some(define), module_types: Some(module_types),
        entry_filenames: Some(ChunkFilenamesOutputOption::String(entry_fmt.into())),
        chunk_filenames: Some(ChunkFilenamesOutputOption::String(chunk_fmt.into())),
        asset_filenames: Some(AssetFilenamesOutputOption::String(asset_fmt.into())),
        resolve: Some(ResolveOptions {
            extensions: Some(vec![".tsx".into(), ".ts".into(), ".jsx".into(), ".js".into(), ".mjs".into(), ".json".into()]),
            condition_names: Some(vec!["browser".into(), "module".into(), "import".into(), "default".into()]),
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn summarize_dist(out_dir: &Path) -> (usize, u64, u64, u64, String) {
    let mut files = 0usize;
    let mut total = 0u64;
    let mut js = 0u64;
    let mut css = 0u64;
    let mut hasher = blake3::Hasher::new();

    let mut paths: Vec<_> = walkdir::WalkDir::new(out_dir)
        .into_iter()
        .flatten()
        .filter(|e| e.file_type().is_file())
        .map(|e| e.into_path())
        .collect();
    paths.sort();

    for p in paths {
        if let Ok(bytes) = fs::read(&p) {
            let len = bytes.len() as u64;
            files += 1;
            total += len;
            match p.extension().and_then(|s| s.to_str()) {
                Some("js") | Some("mjs") => js += len,
                Some("css") => css += len,
                _ => {}
            }
            if let Ok(rel) = p.strip_prefix(out_dir) {
                hasher.update(rel.to_string_lossy().as_bytes());
            }
            hasher.update(&bytes);
        }
    }
    (files, total, js, css, hasher.finalize().to_hex()[..16].to_string())
}
