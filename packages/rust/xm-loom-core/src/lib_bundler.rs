//! 纯 Rust 库模式打包器（`xm-loom lib`：替代 `@xm/ui`、`@xm/captcha` 与 `@xm/game-publish` 的 Vite 构建）

use crate::icons::{compile_css_module, read_css_with_inline_imports};
use anyhow::Result;
use arcstr::ArcStr;
use qore_compiler::{compile_qore_with_diagnostics, CompileQoreOptions};
use regex::Regex;
use rolldown::{
    BundlerBuilder, BundlerOptions, ChunkFilenamesOutputOption, InputItem, LegalComments,
    ModuleType, OutputFormat, Platform, RawCompressOptions, RawMinifyOptions,
    RawMinifyOptionsDetailed, ResolveOptions, SourceMapType,
};
use rolldown_common::{Output, ResolvedExternal};
use rolldown_plugin::{
    HookLoadArgs, HookLoadOutput, HookLoadReturn, HookResolveIdArgs, HookResolveIdOutput,
    HookResolveIdReturn, HookTransformArgs, HookTransformOutput, HookTransformOutputMap,
    HookTransformReturn, HookUsage, Plugin, PluginContext, SharedLoadPluginContext,
    SharedTransformPluginContext,
};
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibAliasRule {
    /// 支持字面精确匹配，或以 `re:` 开头触发正则表达式匹配
    pub find: String,
    pub replacement: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibBuildConfig {
    pub entry: PathBuf,
    pub out_dir: PathBuf,
    pub file_name: String,
    /// `es` | `cjs` | `umd` | `iife`
    pub format: String,
    pub global_name: Option<String>,
    pub css_out: Option<String>,
    /// `none` | `whitespace` | `full`
    pub minify: String,
    pub sourcemap: bool,
    pub keep_outdir: bool,
    pub drop_console: bool,
    pub aliases: Vec<LibAliasRule>,
    /// 支持字面包名、或以 `re:` 开头的正则表达式
    pub externals: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibBuildReport {
    pub ok: bool,
    pub elapsed_ms: u128,
    pub out_file: String,
    pub css_file: Option<String>,
    pub js_bytes: u64,
    pub css_bytes: u64,
}

#[derive(Debug)]
struct CompiledMatcher {
    exact: Option<String>,
    regex: Option<Regex>,
    replacement: String,
}

impl CompiledMatcher {
    fn from_pair(pattern: &str, replacement: String) -> Self {
        if let Some(pat) = pattern.strip_prefix("re:") {
            Self { exact: None, regex: Regex::new(pat).ok(), replacement }
        } else {
            Self { exact: Some(pattern.to_string()), regex: None, replacement }
        }
    }
    fn matches(&self, spec: &str) -> bool {
        self.exact.as_deref() == Some(spec) || self.regex.as_ref().is_some_and(|r| r.is_match(spec))
    }
}

#[derive(Debug)]
struct LibPlugin {
    aliases: Vec<CompiledMatcher>,
    externals: Vec<CompiledMatcher>,
    css_chunks: Arc<Mutex<Vec<String>>>,
}

impl Plugin for LibPlugin {
    fn name(&self) -> Cow<'static, str> {
        Cow::Borrowed("xm-loom:lib")
    }

    fn register_hook_usage(&self) -> HookUsage {
        HookUsage::ResolveId | HookUsage::Load | HookUsage::Transform
    }

    async fn resolve_id(&self, _ctx: &PluginContext, args: &HookResolveIdArgs<'_>) -> HookResolveIdReturn {
        let spec = args.specifier;
        for rule in &self.aliases {
            if rule.matches(spec) {
                return Ok(Some(HookResolveIdOutput::from_id(rule.replacement.as_str())));
            }
        }
        for ext in &self.externals {
            if ext.matches(spec) {
                return Ok(Some(HookResolveIdOutput {
                    id: ArcStr::from(spec),
                    external: Some(ResolvedExternal::Bool(true)),
                    normalize_external_id: Some(false),
                    ..Default::default()
                }));
            }
        }
        Ok(None)
    }

    async fn load(
        &self,
        _ctx: SharedLoadPluginContext,
        args: &HookLoadArgs<'_>,
    ) -> HookLoadReturn {
        let clean = args.id.split('?').next().unwrap_or(args.id);
        if clean.ends_with(".css") && !args.id.starts_with('\0') {
            if let Ok(css_text) = read_css_with_inline_imports(Path::new(clean), 0) {
                let (final_css, js_stub) = if clean.ends_with(".module.css") {
                    compile_css_module(Path::new(clean), &css_text)
                } else {
                    (css_text, "export default '';".to_string())
                };
                self.css_chunks.lock().unwrap().push(final_css);
                return Ok(Some(HookLoadOutput {
                    code: ArcStr::from(js_stub),
                    module_type: Some(ModuleType::Js),
                    ..Default::default()
                }));
            }
        }
        Ok(None)
    }

    async fn transform(
        &self,
        _ctx: SharedTransformPluginContext,
        args: &HookTransformArgs<'_>,
    ) -> HookTransformReturn {
        let clean = args.id.split('?').next().unwrap_or(args.id);
        if clean.ends_with(".tsx") || clean.ends_with(".jsx") {
            let opts = CompileQoreOptions {
                filename: clean.to_string(),
                runtime_module: "@xm/qore-dom".to_string(),
                signals_module: "@xm/qore-signals".to_string(),
                memoize_slots: true,
                strip_types: true,
            };
            let res = compile_qore_with_diagnostics(args.code.as_str(), &opts)
                .map_err(|e| anyhow::anyhow!("qore-compiler 失败 ({clean}): {e}"))?;
            if res.transformed {
                return Ok(Some(HookTransformOutput {
                    code: Some(res.code),
                    map: HookTransformOutputMap::Null,
                    module_type: Some(ModuleType::Ts),
                    ..Default::default()
                }));
            }
        }
        Ok(None)
    }
}

/// 同步执行一次纯 Rust 库模式打包（支持 `es`/`cjs`/`umd`/`iife`、`whitespace` 剥离注释）
pub fn build_lib_sync(cfg: &LibBuildConfig) -> Result<LibBuildReport> {
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    rt.block_on(build_lib_async(cfg))
}

async fn build_lib_async(cfg: &LibBuildConfig) -> Result<LibBuildReport> {
    let started = Instant::now();
    if !cfg.keep_outdir && cfg.out_dir.exists() {
        let _ = fs::remove_dir_all(&cfg.out_dir);
    }
    fs::create_dir_all(&cfg.out_dir)?;

    let aliases = cfg
        .aliases
        .iter()
        .map(|a| CompiledMatcher::from_pair(&a.find, a.replacement.clone()))
        .collect();
    let externals = cfg
        .externals
        .iter()
        .map(|e| CompiledMatcher::from_pair(e, String::new()))
        .collect();

    let css_chunks = Arc::new(Mutex::new(Vec::new()));
    let plugin = LibPlugin { aliases, externals, css_chunks: Arc::clone(&css_chunks) };

    let format = match cfg.format.as_str() {
        "cjs" => OutputFormat::Cjs,
        "umd" => OutputFormat::Umd,
        "iife" => OutputFormat::Iife,
        _ => OutputFormat::Esm,
    };

    let minify = match cfg.minify.as_str() {
        "none" => RawMinifyOptions::Bool(false),
        "whitespace" => RawMinifyOptions::Object(Box::new(RawMinifyOptionsDetailed {
            mangle: None,
            mangle_properties: None,
            compress: Some(RawCompressOptions {
                drop_console: Some(cfg.drop_console),
                drop_debugger: Some(true),
                ..Default::default()
            }),
            remove_whitespace: true,
            ascii_only: false,
            legal_comments: None,
        })),
        _ => RawMinifyOptions::Object(Box::new(RawMinifyOptionsDetailed {
            mangle: Some(Default::default()),
            mangle_properties: None,
            compress: Some(RawCompressOptions {
                drop_console: Some(cfg.drop_console),
                drop_debugger: Some(true),
                max_iterations: Some(2),
                ..Default::default()
            }),
            remove_whitespace: true,
            ascii_only: false,
            legal_comments: None,
        })),
    };

    let mut module_types: FxHashMap<String, ModuleType> = FxHashMap::default();
    module_types.insert(".json".into(), ModuleType::Json);
    for ext in [".png", ".jpg", ".svg", ".webp", ".woff2", ".wasm"] {
        module_types.insert(ext.into(), ModuleType::Asset);
    }

    let cwd = cfg.entry.parent().unwrap_or_else(|| Path::new(".")).to_path_buf();
    let options = BundlerOptions {
        input: Some(vec![InputItem {
            name: Some("entry".to_string()),
            import: cfg.entry.to_string_lossy().to_string(),
        }]),
        cwd: Some(cwd),
        dir: Some(cfg.out_dir.to_string_lossy().to_string()),
        platform: Some(Platform::Browser),
        format: Some(format),
        name: cfg.global_name.clone(),
        minify: Some(minify),
        sourcemap: if cfg.sourcemap { Some(SourceMapType::File) } else { None },
        legal_comments: Some(LegalComments::None),
        entry_filenames: Some(ChunkFilenamesOutputOption::String(cfg.file_name.clone())),
        chunk_filenames: Some(ChunkFilenamesOutputOption::String("chunks/[name]-[hash].js".into())),
        module_types: Some(module_types),
        resolve: Some(ResolveOptions {
            extensions: Some(vec![".tsx".into(), ".ts".into(), ".jsx".into(), ".js".into(), ".mjs".into(), ".json".into()]),
            condition_names: Some(vec!["browser".into(), "module".into(), "import".into(), "default".into()]),
            ..Default::default()
        }),
        ..Default::default()
    };

    let mut bundler = BundlerBuilder::default()
        .with_options(options)
        .with_plugins(vec![LibPlugin::new_shared(plugin)])
        .build()
        .map_err(|e| anyhow::anyhow!("创建天梭库打包器失败: {e}"))?;
    let out = bundler.write().await.map_err(|e| anyhow::anyhow!("天梭库打包失败:\n{e}"))?;
    let _ = bundler.close().await;

    let js_bytes = out.assets.iter().filter_map(|i| match i { Output::Chunk(c) => Some(c.code.len() as u64), _ => None }).sum();
    let (mut css_file, mut css_bytes) = (None, 0u64);
    let combined_css = css_chunks.lock().unwrap().join("\n");
    if let Some(css_name) = &cfg.css_out {
        if !combined_css.is_empty() {
            let p = cfg.out_dir.join(css_name);
            fs::write(&p, combined_css.as_bytes())?;
            css_bytes = combined_css.len() as u64;
            css_file = Some(p.to_string_lossy().to_string());
        }
    }
    Ok(LibBuildReport { ok: true, elapsed_ms: started.elapsed().as_millis(), out_file: cfg.out_dir.join(&cfg.file_name).to_string_lossy().to_string(), css_file, js_bytes, css_bytes })
}
