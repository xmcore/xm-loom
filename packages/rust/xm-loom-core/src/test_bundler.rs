//! 天梭纯 Rust 单测文件编织器（`xm-loom test-bundle`：零 Vitest / 零 Vite 运行全仓 TS/TSX 单测）

use crate::aliases::AliasTable;
use crate::glob_expand::expand_import_meta_glob;
use crate::test_mock::{
    analyze_test_mocks, generate_mock_proxy_code, normalize_mock_key, TestMockPlan,
    MOCK_ORIG_PREFIX, MOCK_PROXY_PREFIX,
};
use anyhow::Result;
use arcstr::ArcStr;
use qore_compiler::{compile_qore_with_diagnostics, CompileQoreOptions};
use rolldown::{
    BundlerBuilder, BundlerOptions, ChunkFilenamesOutputOption, InputItem, ModuleType,
    OutputFormat, Platform, RawMinifyOptions, ResolveOptions,
};
use rolldown_common::ResolvedExternal;
use rolldown_plugin::{
    HookLoadArgs, HookLoadOutput, HookLoadReturn, HookResolveIdArgs, HookResolveIdOutput,
    HookResolveIdReturn, HookTransformArgs, HookTransformOutput, HookTransformOutputMap,
    HookTransformReturn, HookUsage, Plugin, PluginContext, SharedLoadPluginContext,
    SharedTransformPluginContext,
};
use std::borrow::Cow;
use std::fs;
use std::path::{Path, PathBuf};

const EMPTY_MOD_ID: &str = "\0loom-test:empty";
const RAW_PREFIX: &str = "\0loom-test-raw:";
const URL_STUB_PREFIX: &str = "\0loom-test-url:";

fn is_static_asset_path(clean: &str) -> bool {
    let lower = clean.to_ascii_lowercase();
    matches!(
        Path::new(&lower).extension().and_then(|e| e.to_str()),
        Some(
            "webp" | "png" | "jpg" | "jpeg" | "gif" | "svg" | "ico" | "avif"
                | "glb" | "gltf" | "wasm" | "woff" | "woff2" | "ttf" | "eot"
                | "mp3" | "wav" | "ogg" | "mp4" | "webm"
        )
    )
}

fn ext_out(id: &str) -> HookResolveIdOutput {
    HookResolveIdOutput {
        id: ArcStr::from(id),
        external: Some(ResolvedExternal::Bool(true)),
        normalize_external_id: Some(false),
        ..Default::default()
    }
}

fn js_load(code: impl Into<ArcStr>) -> HookLoadOutput {
    HookLoadOutput { code: code.into(), module_type: Some(ModuleType::Js), ..Default::default() }
}

#[derive(Debug)]
struct TestBundlePlugin {
    aliases: AliasTable,
    project_dir: PathBuf,
    tauri_mock_path: PathBuf,
    test_runtime_url: String,
    entry_key: String,
    mock_plan: TestMockPlan,
}

impl Plugin for TestBundlePlugin {
    fn name(&self) -> Cow<'static, str> {
        Cow::Borrowed("xm-loom:test-bundle")
    }

    fn register_hook_usage(&self) -> HookUsage {
        HookUsage::ResolveId | HookUsage::Load | HookUsage::Transform
    }

    async fn resolve_id(&self, _ctx: &PluginContext, args: &HookResolveIdArgs<'_>) -> HookResolveIdReturn {
        let spec = args.specifier;
        if let Some(idx_str) = spec.strip_prefix(MOCK_ORIG_PREFIX) {
            if let Some(real) = idx_str.parse::<usize>().ok().and_then(|i| self.mock_plan.entry(i)).and_then(|e| e.real_path.as_ref()) {
                return Ok(Some(HookResolveIdOutput::from_id(real.to_string_lossy().as_ref())));
            }
            return Ok(Some(HookResolveIdOutput::from_id(EMPTY_MOD_ID)));
        }
        if spec == "vitest" || spec == "@xm/loom/test" || spec == "@xmcore/loom/test" {
            return Ok(Some(ext_out(self.test_runtime_url.as_str())));
        }
        if spec == "virtual:xm.css" || spec == "virtual:uno.css" || spec.ends_with(".css") {
            return Ok(Some(HookResolveIdOutput::from_id(EMPTY_MOD_ID)));
        }
        if let Some(clean) = spec.strip_suffix("?raw") {
            if let Some(p) = self.aliases.resolve_relative(clean, args.importer, &self.project_dir) {
                return Ok(Some(HookResolveIdOutput::from_id(format!("{RAW_PREFIX}{}", p.to_string_lossy()))));
            }
        }
        if let Some(clean) = spec.strip_suffix("?url") {
            return Ok(Some(HookResolveIdOutput::from_id(format!("{URL_STUB_PREFIX}{clean}"))));
        }
        if is_static_asset_path(spec.split('?').next().unwrap_or(spec)) {
            return Ok(Some(HookResolveIdOutput::from_id(format!("{URL_STUB_PREFIX}{spec}"))));
        }
        if spec == "@tauri-apps/api" || spec.starts_with("@tauri-apps/") {
            if let Some(entry) = self.mock_plan.find_by_key(spec) {
                return Ok(Some(HookResolveIdOutput::from_id(format!("{MOCK_PROXY_PREFIX}{}", entry.idx))));
            }
            return Ok(Some(HookResolveIdOutput::from_id(self.tauri_mock_path.to_string_lossy().as_ref())));
        }
        if let Some(entry) = self.mock_plan.find_by_key(spec) {
            return Ok(Some(HookResolveIdOutput::from_id(format!("{MOCK_PROXY_PREFIX}{}", entry.idx))));
        }
        if let Some(resolved) = self.aliases.resolve_relative(spec, args.importer, &self.project_dir) {
            if let Some(entry) = self.mock_plan.find_by_key(&normalize_mock_key(&resolved)) {
                return Ok(Some(HookResolveIdOutput::from_id(format!("{MOCK_PROXY_PREFIX}{}", entry.idx))));
            }
            if self.aliases.resolve(spec).is_some() {
                return Ok(Some(HookResolveIdOutput::from_id(resolved.to_string_lossy().as_ref())));
            }
        }
        if spec.starts_with("node:") || is_bare_node_or_npm_pkg(spec) {
            return Ok(Some(ext_out(spec)));
        }
        Ok(None)
    }

    async fn load(&self, _ctx: SharedLoadPluginContext, args: &HookLoadArgs<'_>) -> HookLoadReturn {
        if args.id == EMPTY_MOD_ID {
            return Ok(Some(js_load("export default {};")));
        }
        if let Some(idx_str) = args.id.strip_prefix(MOCK_PROXY_PREFIX) {
            if let Some(entry) = idx_str.parse::<usize>().ok().and_then(|i| self.mock_plan.entry(i)) {
                return Ok(Some(js_load(generate_mock_proxy_code(entry))));
            }
        }
        if let Some(stub_spec) = args.id.strip_prefix(URL_STUB_PREFIX) {
            return Ok(Some(js_load(format!("export default {};", serde_json::to_string(stub_spec)?))));
        }
        if let Some(raw_path) = args.id.strip_prefix(RAW_PREFIX) {
            let text = fs::read_to_string(raw_path)?;
            return Ok(Some(js_load(format!("export default {};", serde_json::to_string(&text)?))));
        }
        let clean = args.id.split('?').next().unwrap_or(args.id);
        if clean.ends_with(".css") {
            return Ok(Some(js_load("export default {};")));
        }
        if let Some(ref rewritten) = self.mock_plan.rewritten_entry_source {
            if normalize_mock_key(Path::new(clean)) == self.entry_key {
                let mt = match Path::new(clean).extension().and_then(|e| e.to_str()) {
                    Some("tsx") => ModuleType::Tsx,
                    Some("jsx") => ModuleType::Jsx,
                    Some("ts") => ModuleType::Ts,
                    _ => ModuleType::Js,
                };
                return Ok(Some(HookLoadOutput {
                    code: ArcStr::from(rewritten.as_str()),
                    module_type: Some(mt),
                    ..Default::default()
                }));
            }
        }
        Ok(None)
    }

    async fn transform(&self, _ctx: SharedTransformPluginContext, args: &HookTransformArgs<'_>) -> HookTransformReturn {
        let clean = args.id.split('?').next().unwrap_or(args.id);
        let mut working = None;
        if (clean.ends_with(".ts") || clean.ends_with(".tsx")) && !clean.contains("node_modules") {
            if let Some(expanded) = expand_import_meta_glob(args.code.as_str(), Path::new(clean)) {
                working = Some(expanded);
            }
        }
        if clean.ends_with(".tsx") || clean.ends_with(".jsx") {
            let src = working.as_deref().unwrap_or(args.code.as_str());
            let opts = CompileQoreOptions {
                filename: clean.to_string(),
                runtime_module: "@xm/qore-dom".to_string(),
                signals_module: "@xm/qore-signals".to_string(),
                memoize_slots: true,
                strip_types: true,
            };
            let res = compile_qore_with_diagnostics(src, &opts)
                .map_err(|e| anyhow::anyhow!("qore-compiler 测试编译失败 ({clean}): {e}"))?;
            if res.transformed {
                return Ok(Some(HookTransformOutput {
                    code: Some(res.code),
                    map: HookTransformOutputMap::Null,
                    module_type: Some(ModuleType::Ts),
                    ..Default::default()
                }));
            }
        }
        if let Some(code) = working {
            return Ok(Some(HookTransformOutput { code: Some(code), map: HookTransformOutputMap::Null, ..Default::default() }));
        }
        Ok(None)
    }
}

/// 将单测 TS/TSX 文件编译为可直接被 Node 22+ 原生执行的 ESM `.mjs`
pub fn compile_test_file_sync(
    test_file: &Path,
    monorepo_root: &Path,
    out_dir: &Path,
    test_runtime_url: &str,
) -> Result<PathBuf> {
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    rt.block_on(compile_test_file_async(test_file, monorepo_root, out_dir, test_runtime_url))
}

async fn compile_test_file_async(
    test_file: &Path,
    monorepo_root: &Path,
    out_dir: &Path,
    test_runtime_url: &str,
) -> Result<PathBuf> {
    fs::create_dir_all(out_dir)?;
    let abs_test = strip_win_verbatim(fs::canonicalize(test_file).unwrap_or_else(|_| test_file.to_path_buf()));
    let project_dir = locate_package_dir(&abs_test).unwrap_or_else(|| abs_test.parent().unwrap_or(monorepo_root).to_path_buf());
    let aliases = AliasTable::build(&monorepo_root.join("packages/frontend"), &project_dir);
    let tauri_mock_path = {
        let loom_mock = monorepo_root.join("packages/toolchain/loom-config/src/tauri-mock.ts");
        if loom_mock.is_file() { loom_mock } else { monorepo_root.join("packages/toolchain/vite-config/src/tauri-mock.ts") }
    };
    let mock_plan = analyze_test_mocks(&abs_test, &aliases, &project_dir, &tauri_mock_path);
    let entry_key = normalize_mock_key(&abs_test);

    let hash = &blake3::hash(abs_test.to_string_lossy().as_bytes()).to_hex()[..12];
    let stem = abs_test.file_stem().and_then(|s| s.to_str()).unwrap_or("spec");
    let out_name = format!("{stem}-{hash}.mjs");

    let plugin = TestBundlePlugin {
        aliases,
        project_dir: project_dir.clone(),
        tauri_mock_path,
        test_runtime_url: test_runtime_url.to_string(),
        entry_key,
        mock_plan,
    };

    let options = BundlerOptions {
        input: Some(vec![InputItem { name: Some("spec".into()), import: abs_test.to_string_lossy().to_string() }]),
        cwd: Some(project_dir),
        dir: Some(out_dir.to_string_lossy().to_string()),
        platform: Some(Platform::Node),
        format: Some(OutputFormat::Esm),
        minify: Some(RawMinifyOptions::Bool(false)),
        entry_filenames: Some(ChunkFilenamesOutputOption::String(out_name.clone())),
        chunk_filenames: Some(ChunkFilenamesOutputOption::String("chunk-[hash].mjs".into())),
        resolve: Some(ResolveOptions {
            extensions: Some(vec![".tsx".into(), ".ts".into(), ".jsx".into(), ".js".into(), ".mjs".into(), ".json".into()]),
            condition_names: Some(vec!["node".into(), "module".into(), "import".into(), "default".into()]),
            ..Default::default()
        }),
        ..Default::default()
    };

    let mut bundler = BundlerBuilder::default()
        .with_options(options)
        .with_plugins(vec![TestBundlePlugin::new_shared(plugin)])
        .build()
        .map_err(|e| anyhow::anyhow!("创建天梭测试编织器失败: {e}"))?;
    bundler.write().await.map_err(|e| anyhow::anyhow!("编译单测文件失败 ({}):\n{e}", abs_test.display()))?;
    let _ = bundler.close().await;
    Ok(out_dir.join(out_name))
}

fn locate_package_dir(start: &Path) -> Option<PathBuf> {
    let mut cur = start.parent()?;
    for _ in 0..8 {
        if cur.join("package.json").is_file() { return Some(cur.to_path_buf()); }
        cur = cur.parent()?;
    }
    None
}

fn strip_win_verbatim(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\") { PathBuf::from(rest) } else { p }
}

fn is_bare_node_or_npm_pkg(spec: &str) -> bool {
    if spec.starts_with('.') || spec.starts_with('/') || spec.starts_with("~/") || spec.starts_with("@/") || spec == "@" {
        return false;
    }
    if spec.starts_with("@xm/") || spec.starts_with("@tauri-apps/") { return false; }
    if spec.len() >= 2 && spec.as_bytes()[1] == b':' { return false; }
    true
}
