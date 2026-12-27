//! 双层内存态 Bundled-Dev 编织器（零落盘 + 跨产品共享 Vendor CAS + 业务 `src/` 亚 20ms 微重织）

use crate::config::LoomBuildConfig;
use crate::dev_cache::{VendorBundleRecord, WorkspaceSharedPool};
use crate::dev_scan::{
    collect_external_specifiers, compute_vendor_fingerprint, guess_mime, make_dev_bundler_options,
    output_to_bytes, vendor_entry_name,
};
use crate::html::extract_html_entry;
use crate::icons::compile_icons_css;
use crate::plugin::{BuildRuntimeState, LoomUnifiedPlugin};
use anyhow::Result;
use rolldown::{BundlerBuilder, InputItem};
use rolldown_plugin::Plugin;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::sync::Arc;
use std::time::Instant;
use xm_css_core::{merge_and_order_css, BASE_RESET_CSS};

/// 内存态开发编译产物（无任何 `dist/` 落盘 I/O）
#[derive(Debug, Clone)]
pub struct DevBundleSnapshot {
    pub vendor: Arc<VendorBundleRecord>,
    /// 全仓共享超轻截屏/录屏/活贴图独立开发包（与宿主业务与 20MB Vendor 完全隔离，0ms 复用）
    pub eco_snap: Option<Arc<VendorBundleRecord>>,
    /// 仅当前产品 App 层产出：`__loom/app.js`、懒加载 chunk、App `?url` 资产等
    pub app_files: BTreeMap<String, (String, Arc<[u8]>)>,
    pub style_css: Arc<[u8]>,
    pub app_js_hash: String,
    pub style_css_hash: String,
    pub stats: DevCompileStats,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DevCompileStats {
    pub vendor_cache_hit: bool,
    pub vendor_ms: u128,
    pub app_ms: u128,
    pub total_ms: u128,
    pub vendor_entries: usize,
    pub app_files_count: usize,
    pub style_css_bytes: usize,
}

/// 执行完整的双层开发编译（冷启或依赖变动时调用）
pub async fn compile_dev_full(
    cfg: &LoomBuildConfig,
    pool: &Arc<WorkspaceSharedPool>,
    packages_stamp: &str,
    dev_port: u16,
) -> Result<DevBundleSnapshot> {
    compile_dev_inner(cfg, pool, None, packages_stamp, dev_port).await
}

/// 增量热重织（优先 0ms 复用既有 Vendor；仅当 `src/` 新增了未预打包外部依赖时才刷新 Vendor）
pub async fn compile_dev_incremental(
    cfg: &LoomBuildConfig,
    pool: &Arc<WorkspaceSharedPool>,
    prev_vendor: &Arc<VendorBundleRecord>,
    packages_stamp: &str,
    dev_port: u16,
) -> Result<DevBundleSnapshot> {
    compile_dev_inner(cfg, pool, Some(prev_vendor), packages_stamp, dev_port).await
}

async fn compile_dev_inner(
    cfg: &LoomBuildConfig,
    pool: &Arc<WorkspaceSharedPool>,
    prev_vendor: Option<&Arc<VendorBundleRecord>>,
    packages_stamp: &str,
    dev_port: u16,
) -> Result<DevBundleSnapshot> {
    let total_start = Instant::now();
    crate::portal_hooks::sync_portal_screenshot_manifest(cfg);
    let specs = collect_external_specifiers(cfg);
    let (vendor, vendor_hit, vendor_ms) = match prev_vendor {
        Some(prev) if specs.iter().all(|s| prev.spec_to_url.contains_key(s)) => {
            (Arc::clone(prev), true, 0u128)
        }
        _ => ensure_vendor_bundle(cfg, pool, &specs, packages_stamp).await?,
    };
    let eco_snap = crate::eco_snap_boot::ensure_dev_eco_snap_bundle(cfg, pool, packages_stamp)
        .await
        .ok()
        .flatten();

    let app_start = Instant::now();
    let (app_files, style_css, app_js_hash, style_css_hash) =
        compile_app_layer(cfg, pool, &vendor, dev_port).await?;
    let app_ms = app_start.elapsed().as_millis();

    let stats = DevCompileStats {
        vendor_cache_hit: vendor_hit,
        vendor_ms,
        app_ms,
        total_ms: total_start.elapsed().as_millis(),
        vendor_entries: vendor.spec_to_url.len(),
        app_files_count: app_files.len(),
        style_css_bytes: style_css.len(),
    };
    Ok(DevBundleSnapshot {
        vendor,
        eco_snap,
        app_files,
        style_css,
        app_js_hash,
        style_css_hash,
        stats,
    })
}

async fn ensure_vendor_bundle(
    cfg: &LoomBuildConfig,
    pool: &Arc<WorkspaceSharedPool>,
    specs: &[String],
    packages_stamp: &str,
) -> Result<(Arc<VendorBundleRecord>, bool, u128)> {
    let started = Instant::now();
    let fp = compute_vendor_fingerprint(specs, cfg.needs_tauri_mock(), packages_stamp);
    if let Some(hit) = pool.get_vendor_bundle(&fp) {
        return Ok((hit, true, started.elapsed().as_millis()));
    }

    let mut inputs = Vec::with_capacity(specs.len());
    let mut spec_to_url = BTreeMap::new();
    for spec in specs {
        let entry_name = vendor_entry_name(spec);
        let url = format!("/__loom/v/{entry_name}.js");
        spec_to_url.insert(spec.clone(), url);
        inputs.push(InputItem {
            name: Some(entry_name),
            import: spec.clone(),
        });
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
        inputs,
        dev_cfg.build_shared_dev_vendor_defines(),
        "__loom/v/[name].js",
        "__loom/v/c-[hash].js",
        "assets/a-[hash].[ext]",
    );

    let mut bundler = BundlerBuilder::default()
        .with_options(options)
        .with_plugins(vec![LoomUnifiedPlugin::new_shared(plugin)])
        .build()
        .map_err(|e| anyhow::anyhow!("创建共享 Vendor 预打包器失败: {e:?}"))?;
    let output = bundler
        .generate()
        .await
        .map_err(|e| anyhow::anyhow!("生成共享 Vendor 内存包失败: {e:?}"))?;
    let _ = bundler.close().await;

    let mut files: BTreeMap<String, (String, String)> = BTreeMap::new();
    for item in output.assets {
        let (fname, bytes) = output_to_bytes(item);
        let mime = guess_mime(&fname);
        let hex = pool.intern_blob(bytes, true)?;
        files.insert(fname, (mime, hex));
    }
    for (rel, bytes) in state.emitted_assets.lock().unwrap().iter() {
        let mime = guess_mime(rel);
        let hex = pool.intern_blob(bytes.clone(), true)?;
        files.insert(rel.clone(), (mime, hex));
    }

    let (utility_css, css_icons) = {
        let g = state.css_collector.lock().unwrap();
        (g.emit_utility_css(), g.all_icons())
    };
    let icons_css = compile_icons_css(&css_icons, &cfg.monorepo_root);
    let imported_css = state.imported_css_chunks.lock().unwrap().join("\n");

    let rec = VendorBundleRecord {
        fingerprint: fp,
        spec_to_url,
        files,
        imported_css,
        icons_css,
        utility_css,
        css_icons,
    };
    let arc = pool.put_vendor_bundle(rec);
    Ok((arc, false, started.elapsed().as_millis()))
}

async fn compile_app_layer(
    cfg: &LoomBuildConfig,
    pool: &Arc<WorkspaceSharedPool>,
    vendor: &Arc<VendorBundleRecord>,
    dev_port: u16,
) -> Result<(BTreeMap<String, (String, Arc<[u8]>)>, Arc<[u8]>, String, String)> {
    let entry_path = extract_html_entry(&cfg.product_dir)?;
    let mut dev_cfg = cfg.clone();
    dev_cfg.enable_security = false;
    dev_cfg.base = "/".to_string();

    let state = Arc::new(BuildRuntimeState::default());
    if let Ok(html_src) = fs::read_to_string(dev_cfg.product_dir.join("index.html")) {
        if let Ok(mut g) = state.css_collector.lock() {
            g.ingest_source("index.html", &html_src);
        }
    }

    let ext_map = Arc::new(vendor.spec_to_url.clone());
    let plugin = LoomUnifiedPlugin::new_with_dev(
        dev_cfg.clone(),
        Arc::clone(&state),
        Some(Arc::clone(pool)),
        Some(ext_map),
    );
    let options = make_dev_bundler_options(
        &dev_cfg,
        vec![InputItem {
            name: Some("app".to_string()),
            import: entry_path.to_string_lossy().to_string(),
        }],
        dev_cfg.build_define_map_with_mode(true, Some(dev_port)),
        "__loom/app.js",
        "__loom/c-[hash].js",
        "assets/a-[hash].[ext]",
    );

    let mut bundler = BundlerBuilder::default()
        .with_options(options)
        .with_plugins(vec![LoomUnifiedPlugin::new_shared(plugin)])
        .build()
        .map_err(|e| anyhow::anyhow!("创建 App 微重织器失败: {e:?}"))?;
    let output = bundler
        .generate()
        .await
        .map_err(|e| anyhow::anyhow!("生成 App 内存包失败: {e:?}"))?;
    let _ = bundler.close().await;

    let mut app_files: BTreeMap<String, (String, Arc<[u8]>)> = BTreeMap::new();
    let mut js_hasher = blake3::Hasher::new();
    for item in output.assets {
        let (fname, bytes) = output_to_bytes(item);
        if fname.ends_with(".js") {
            js_hasher.update(fname.as_bytes());
            js_hasher.update(&bytes);
        }
        let mime = guess_mime(&fname);
        app_files.insert(fname, (mime, Arc::from(bytes)));
    }
    for (rel, bytes) in state.emitted_assets.lock().unwrap().iter() {
        let mime = guess_mime(rel);
        app_files.insert(rel.clone(), (mime, Arc::from(bytes.clone())));
    }

    let (app_util_css, app_icons) = {
        let g = state.css_collector.lock().unwrap();
        (g.emit_utility_css(), g.all_icons())
    };
    let vendor_icon_set: BTreeSet<&str> = vendor.css_icons.iter().map(String::as_str).collect();
    let extra_icons: Vec<String> = app_icons
        .into_iter()
        .filter(|i| !vendor_icon_set.contains(i.as_str()))
        .collect();
    let app_icons_css = if extra_icons.is_empty() {
        String::new()
    } else {
        compile_icons_css(&extra_icons, &cfg.monorepo_root)
    };
    let app_imported = state.imported_css_chunks.lock().unwrap().join("\n");
    // 严格层叠：BASE_RESET_CSS -> Vendor/App 静态导入 CSS -> 图标与全量原子类统一排序（防 @media 被覆盖）
    let unified_utilities = merge_and_order_css(&[
        &vendor.icons_css,
        &app_icons_css,
        &vendor.utility_css,
        &app_util_css,
    ]);
    let parts = [BASE_RESET_CSS, &vendor.imported_css, &app_imported, &unified_utilities];
    let full_css = parts.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n");
    let style_hash = blake3::hash(full_css.as_bytes()).to_hex()[..16].to_string();
    let app_js_hash = js_hasher.finalize().to_hex()[..16].to_string();
    Ok((app_files, Arc::from(full_css.into_bytes()), app_js_hash, style_hash))
}
