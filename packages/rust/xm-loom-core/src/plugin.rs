//! 天梭单趟融合 Rust 原生插件（零 JS 插件 · 零 WASM 往返）

use crate::aliases::AliasTable;
use crate::config::LoomBuildConfig;
use crate::dev_cache::WorkspaceSharedPool;
use crate::env_normalize::normalize_import_meta_env;
use crate::glob_expand::{expand_import_meta_glob, rewrite_import_meta_urls};
use crate::plugin_load::{
    load_special_module, ECO_SNAP_ENTRY_ID, ECO_SNAP_NOOP_ID, RAW_PREFIX, SPATIAL_BOOT_ENTRY_ID,
    STREAM_STUB_ID, URL_PREFIX, VIRTUAL_CSS_ID,
};
use crate::security::{maybe_inject_anti_debug, protect_sensitive_strings};
use arcstr::ArcStr;
use qore_compiler::{compile_qore_with_diagnostics, CompileQoreOptions};
use rolldown_common::{ModuleType, ResolvedExternal};
use rolldown_plugin::{
    HookLoadArgs, HookLoadReturn, HookRenderChunkArgs, HookRenderChunkOutput,
    HookRenderChunkReturn, HookResolveIdArgs, HookResolveIdOutput, HookResolveIdReturn,
    HookTransformArgs, HookTransformOutput, HookTransformOutputMap, HookTransformReturn,
    HookUsage, Plugin, PluginContext, SharedLoadPluginContext, SharedTransformPluginContext,
};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use xm_css_core::IncrementalCssCollector;

/// 构建期间共享收集态（零锁争用汇总全图 CSS、图标、?url 资产与安全保护统计）
#[derive(Debug, Default)]
pub struct BuildRuntimeState {
    pub css_collector: Mutex<IncrementalCssCollector>,
    pub imported_css_chunks: Mutex<Vec<String>>,
    pub emitted_assets: Mutex<BTreeMap<String, Vec<u8>>>,
    pub qore_transformed: AtomicUsize,
    pub strings_protected: AtomicUsize,
    pub modules_seen: AtomicUsize,
}

#[derive(Debug)]
pub struct LoomUnifiedPlugin {
    cfg: LoomBuildConfig,
    aliases: AliasTable,
    product_deps: Vec<String>,
    state: Arc<BuildRuntimeState>,
    shared_pool: Option<Arc<WorkspaceSharedPool>>,
    external_map: Option<Arc<BTreeMap<String, String>>>,
    eco_snap_isolated: bool,
}

impl LoomUnifiedPlugin {
    pub fn new(cfg: LoomBuildConfig, state: Arc<BuildRuntimeState>) -> Self {
        Self::new_with_dev(cfg, state, None, None)
    }

    pub fn new_with_dev(
        cfg: LoomBuildConfig,
        state: Arc<BuildRuntimeState>,
        shared_pool: Option<Arc<WorkspaceSharedPool>>,
        external_map: Option<Arc<BTreeMap<String, String>>>,
    ) -> Self {
        let aliases = cfg.build_alias_rules();
        let product_deps = cfg.read_product_deps();
        Self { cfg, aliases, product_deps, state, shared_pool, external_map, eco_snap_isolated: false }
    }

    pub fn with_eco_snap_isolation(mut self) -> Self {
        self.eco_snap_isolated = true;
        self
    }
}

impl Plugin for LoomUnifiedPlugin {
    fn name(&self) -> Cow<'static, str> {
        Cow::Borrowed("xm-loom:unified")
    }

    fn register_hook_usage(&self) -> HookUsage {
        HookUsage::ResolveId | HookUsage::Load | HookUsage::Transform | HookUsage::RenderChunk
    }

    async fn resolve_id(
        &self,
        _ctx: &PluginContext,
        args: &HookResolveIdArgs<'_>,
    ) -> HookResolveIdReturn {
        let spec = args.specifier;

        if spec == "virtual:xm.css" || spec == "virtual:uno.css" {
            return Ok(Some(HookResolveIdOutput::from_id(VIRTUAL_CSS_ID)));
        }
        if spec == ECO_SNAP_ENTRY_ID {
            return Ok(Some(HookResolveIdOutput::from_id(ECO_SNAP_ENTRY_ID)));
        }
        if spec == SPATIAL_BOOT_ENTRY_ID {
            return Ok(Some(HookResolveIdOutput::from_id(SPATIAL_BOOT_ENTRY_ID)));
        }
        if self.eco_snap_isolated {
            let from_eco = args.importer.is_some_and(|i| i.replace('\\', "/").contains("/ecoSnap/"));
            if spec == "@xm/brand"
                || spec == "@xm/shell"
                || (from_eco && matches!(spec, "../index" | "../externalWindow" | "./ecoSnapCloudSync"))
            {
                return Ok(Some(HookResolveIdOutput::from_id(ECO_SNAP_NOOP_ID)));
            }
        }
        if let Some(ext_map) = &self.external_map {
            if let Some(url) = ext_map.get(spec) {
                return Ok(Some(HookResolveIdOutput {
                    id: ArcStr::from(url.as_str()),
                    external: Some(ResolvedExternal::Bool(true)),
                    normalize_external_id: Some(false),
                    ..Default::default()
                }));
            }
        }
        if spec == "stream"
            && args
                .importer
                .is_some_and(|imp| imp.replace('\\', "/").contains("/jmuxer/"))
        {
            return Ok(Some(HookResolveIdOutput::from_id(STREAM_STUB_ID)));
        }
        if let Some(clean) = spec.strip_suffix("?raw") {
            if let Some(p) = self.aliases.resolve_relative(clean, args.importer, &self.cfg.product_dir) {
                return Ok(Some(HookResolveIdOutput::from_id(format!("{RAW_PREFIX}{}", p.to_string_lossy()))));
            }
        }
        if let Some(clean) = spec.strip_suffix("?url") {
            if let Some(p) = self.aliases.resolve_relative(clean, args.importer, &self.cfg.product_dir) {
                return Ok(Some(HookResolveIdOutput::from_id(format!("{URL_PREFIX}{}", p.to_string_lossy()))));
            }
        }
        if spec == "@tauri-apps/api" || spec.starts_with("@tauri-apps/") {
            let mock = self.cfg.tauri_mock_path();
            if self.cfg.needs_tauri_mock() {
                return Ok(Some(HookResolveIdOutput::from_id(mock.to_string_lossy().as_ref())));
            }
            let base_pkg = spec.split('/').take(2).collect::<Vec<_>>().join("/");
            if !self.product_deps.iter().any(|d| d == &base_pkg) {
                return Ok(Some(HookResolveIdOutput::from_id(mock.to_string_lossy().as_ref())));
            }
            return Ok(None);
        }
        if let Some(resolved) = self.aliases.resolve(spec) {
            return Ok(Some(HookResolveIdOutput::from_id(resolved.to_string_lossy().as_ref())));
        }
        Ok(None)
    }

    async fn load(
        &self,
        _ctx: SharedLoadPluginContext,
        args: &HookLoadArgs<'_>,
    ) -> HookLoadReturn {
        load_special_module(args.id, &self.cfg, &self.state)
    }

    async fn transform(
        &self,
        _ctx: SharedTransformPluginContext,
        args: &HookTransformArgs<'_>,
    ) -> HookTransformReturn {
        self.state.modules_seen.fetch_add(1, Ordering::Relaxed);
        let clean_id = args.id.split('?').next().unwrap_or(args.id);
        let is_tsx_jsx = clean_id.ends_with(".tsx") || clean_id.ends_with(".jsx");
        let is_ts = clean_id.ends_with(".ts");
        let is_js = clean_id.ends_with(".js") || clean_id.ends_with(".mjs");
        let is_in_node_modules = clean_id.contains("node_modules");

        if !is_in_node_modules && (is_tsx_jsx || is_ts) {
            if let Ok(mut guard) = self.state.css_collector.lock() {
                guard.ingest_source(clean_id, args.code.as_str());
            }
        }

        let mut working: Option<String> = None;
        if !is_in_node_modules && (is_ts || is_tsx_jsx || is_js) {
            if let Some(normalized) = normalize_import_meta_env(args.code.as_str()) {
                working = Some(normalized);
            }
        }
        if !is_in_node_modules && (is_ts || is_tsx_jsx) {
            let src_ref = working.as_deref().unwrap_or(args.code.as_str());
            if let Some(expanded) = expand_import_meta_glob(src_ref, Path::new(clean_id)) {
                working = Some(expanded);
            }
        }
        if is_ts || is_tsx_jsx || is_js {
            let src_ref = working.as_deref().unwrap_or(args.code.as_str());
            if src_ref.contains("import.meta.url") && src_ref.contains("new URL") {
                if let Ok(mut assets) = self.state.emitted_assets.lock() {
                    if let Some(rewritten) = rewrite_import_meta_urls(
                        src_ref,
                        Path::new(clean_id),
                        &self.cfg.base,
                        self.cfg.enable_security,
                        &mut assets,
                    ) {
                        working = Some(rewritten);
                    }
                }
            }
        }
        if self.cfg.enable_security && (is_ts || is_tsx_jsx) {
            let src_ref = working.as_deref().unwrap_or(args.code.as_str());
            if let Some(injected) = maybe_inject_anti_debug(clean_id, src_ref) {
                working = Some(injected);
            }
        }

        if is_tsx_jsx {
            let src_ref = working.as_deref().unwrap_or(args.code.as_str());
            let cache_key = self.shared_pool.as_ref().map(|_| {
                let mut h = blake3::Hasher::new();
                h.update(clean_id.as_bytes());
                h.update(&[0u8]);
                h.update(src_ref.as_bytes());
                *h.finalize().as_bytes()
            });
            if let (Some(pool), Some(key)) = (&self.shared_pool, cache_key) {
                if let Some(cached) = pool.get_qore_transform(&key) {
                    self.state.qore_transformed.fetch_add(1, Ordering::Relaxed);
                    return Ok(Some(HookTransformOutput {
                        code: Some(cached.to_string()),
                        map: HookTransformOutputMap::Null,
                        module_type: Some(ModuleType::Ts),
                        ..Default::default()
                    }));
                }
            }
            let opts = CompileQoreOptions {
                filename: clean_id.to_string(),
                runtime_module: "@xm/qore-dom".to_string(),
                signals_module: "@xm/qore-signals".to_string(),
                memoize_slots: true,
                strip_types: true,
            };
            let res = compile_qore_with_diagnostics(src_ref, &opts)
                .map_err(|e| anyhow::anyhow!("qore-compiler 编译失败 ({clean_id}): {e}"))?;
            if res.transformed {
                if let (Some(pool), Some(key)) = (&self.shared_pool, cache_key) {
                    pool.put_qore_transform(key, Arc::from(res.code.as_str()));
                }
                self.state.qore_transformed.fetch_add(1, Ordering::Relaxed);
                return Ok(Some(HookTransformOutput {
                    code: Some(res.code),
                    map: HookTransformOutputMap::Null,
                    module_type: Some(ModuleType::Ts),
                    ..Default::default()
                }));
            }
        }

        if let Some(code) = working {
            return Ok(Some(HookTransformOutput {
                code: Some(code),
                map: HookTransformOutputMap::Null,
                ..Default::default()
            }));
        }
        Ok(None)
    }

    async fn render_chunk(
        &self,
        _ctx: &PluginContext,
        args: &HookRenderChunkArgs<'_>,
    ) -> HookRenderChunkReturn {
        if !self.cfg.enable_security || args.chunk.filename.as_str().contains("vendor-") {
            return Ok(None);
        }
        let (protected, count) = protect_sensitive_strings(args.code.as_str(), args.chunk.filename.as_str());
        if count == 0 {
            return Ok(None);
        }
        self.state.strings_protected.fetch_add(count, Ordering::Relaxed);
        Ok(Some(HookRenderChunkOutput {
            code: protected,
            map: HookTransformOutputMap::Null,
        }))
    }
}
