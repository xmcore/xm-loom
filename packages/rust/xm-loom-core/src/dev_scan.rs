//! 开发态扫描与打包选项辅助（从 `dev_bundler.rs` 解耦以严守单文件 ≤ 300 行）

use crate::aliases::AliasTable;
use crate::config::LoomBuildConfig;
use regex::Regex;
use rolldown::{
    AssetFilenamesOutputOption, BundlerOptions, ChunkFilenamesOutputOption, InputItem,
    LegalComments, ModuleType, OutputFormat, Platform, RawMinifyOptions, ResolveOptions,
};
use rolldown_common::{Output, StrOrBytes};
use rolldown_utils::indexmap::FxIndexMap;
use rustc_hash::FxHashMap;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::sync::OnceLock;

/// 扫描产品 `src/` 中所有真实可解析的外部裸模块说明符（耗时 < 2ms）
pub fn collect_external_specifiers(cfg: &LoomBuildConfig) -> Vec<String> {
    static IMPORT_RE: OnceLock<Regex> = OnceLock::new();
    let re = IMPORT_RE.get_or_init(|| {
        Regex::new(r#"(?:from\s*|import\s*\(\s*|import\s+)['"]([^'"\r\n]+)['"]"#).unwrap()
    });
    let aliases = cfg.build_alias_rules();
    let mut set: BTreeSet<String> = BTreeSet::new();
    // 强制并入 Qore 编译器自动注入的核心运行时，保证全应用唯一 Signal/DOM 单例
    for core_pkg in ["@xm/qore-dom", "@xm/qore-signals", "@xm/qore"] {
        if aliases.resolve(core_pkg).is_some() {
            set.insert(core_pkg.to_string());
        }
    }

    let src_dir = cfg.product_dir.join("src");
    for entry in walkdir::WalkDir::new(&src_dir).into_iter().flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("");
        if !matches!(ext, "ts" | "tsx" | "js" | "jsx" | "mjs") {
            continue;
        }
        let Ok(code) = fs::read_to_string(path) else { continue };
        for cap in re.captures_iter(&code) {
            let spec = cap[1].trim();
            if is_resolvable_external_spec(spec, &aliases, cfg) {
                set.insert(spec.to_string());
            }
        }
    }
    set.into_iter().collect()
}

fn is_resolvable_external_spec(spec: &str, aliases: &AliasTable, cfg: &LoomBuildConfig) -> bool {
    if spec.is_empty()
        || spec.starts_with('.')
        || spec.starts_with('/')
        || spec.starts_with("~/")
        || spec.starts_with("@/")
        || spec == "@"
        || spec.starts_with("virtual:")
        || spec.starts_with("http://")
        || spec.starts_with("https://")
        || spec.contains('?')
    {
        return false;
    }
    if spec == "@tauri-apps/api" || spec.starts_with("@tauri-apps/") {
        return true;
    }
    if aliases.resolve(spec).is_some() {
        return true;
    }
    let pkg_root = extract_npm_pkg_name(spec);
    cfg.product_dir.join("node_modules").join(&pkg_root).exists()
        || cfg.monorepo_root.join("node_modules").join(&pkg_root).exists()
}

fn extract_npm_pkg_name(spec: &str) -> String {
    let mut parts = spec.split('/');
    match (parts.next(), parts.next()) {
        (Some(scope), Some(name)) if scope.starts_with('@') => format!("{scope}/{name}"),
        (Some(name), _) => name.to_string(),
        _ => spec.to_string(),
    }
}

/// 计算 `packages/frontend/*/src` 轻量时间戳签名（冷启算 1 次，之后由 `notify` 驱动更新）
pub fn compute_workspace_packages_stamp(monorepo_root: &Path) -> String {
    let mut hasher = blake3::Hasher::new();
    let pkg_root = monorepo_root.join("packages/frontend");
    if let Ok(rd) = fs::read_dir(&pkg_root) {
        let mut dirs: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        dirs.sort();
        for dir in dirs {
            let src = dir.join("src");
            if !src.is_dir() {
                continue;
            }
            for e in walkdir::WalkDir::new(src).into_iter().flatten() {
                if !e.file_type().is_file() {
                    continue;
                }
                if let Ok(meta) = e.metadata() {
                    hasher.update(e.path().to_string_lossy().as_bytes());
                    hasher.update(&meta.len().to_le_bytes());
                    if let Ok(m) = meta.modified() {
                        if let Ok(d) = m.duration_since(std::time::UNIX_EPOCH) {
                            hasher.update(&d.as_secs().to_le_bytes());
                        }
                    }
                }
            }
        }
    }
    hasher.finalize().to_hex()[..16].to_string()
}

pub fn compute_vendor_fingerprint(specs: &[String], needs_tauri_mock: bool, pkg_stamp: &str) -> String {
    let mut h = blake3::Hasher::new();
    h.update(b"loom-vendor-v6:");
    h.update(if needs_tauri_mock { b"mock1:" } else { b"mock0:" });
    h.update(pkg_stamp.as_bytes());
    for s in specs {
        h.update(b"\n");
        h.update(s.as_bytes());
    }
    h.finalize().to_hex()[..16].to_string()
}

pub fn vendor_entry_name(spec: &str) -> String {
    let h = &blake3::hash(spec.as_bytes()).to_hex()[..10];
    format!("v_{h}")
}

pub fn make_dev_bundler_options(
    cfg: &LoomBuildConfig,
    inputs: Vec<InputItem>,
    defines: BTreeMap<String, String>,
    entry_fmt: &str,
    chunk_fmt: &str,
    asset_fmt: &str,
) -> BundlerOptions {
    let mut define = FxIndexMap::default();
    for (k, v) in defines {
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

    BundlerOptions {
        input: Some(inputs),
        cwd: Some(cfg.product_dir.clone()),
        platform: Some(Platform::Browser),
        format: Some(OutputFormat::Esm),
        minify: Some(RawMinifyOptions::Bool(false)),
        keep_names: Some(true),
        legal_comments: Some(LegalComments::None),
        define: Some(define),
        module_types: Some(module_types),
        entry_filenames: Some(ChunkFilenamesOutputOption::String(entry_fmt.to_string())),
        chunk_filenames: Some(ChunkFilenamesOutputOption::String(chunk_fmt.to_string())),
        asset_filenames: Some(AssetFilenamesOutputOption::String(asset_fmt.to_string())),
        resolve: Some(ResolveOptions {
            extensions: Some(vec![
                ".tsx".into(), ".ts".into(), ".jsx".into(), ".js".into(), ".mjs".into(), ".json".into(),
            ]),
            condition_names: Some(vec![
                "development".into(), "browser".into(), "module".into(), "import".into(), "default".into(),
            ]),
            ..Default::default()
        }),
        ..Default::default()
    }
}

pub fn output_to_bytes(item: Output) -> (String, Vec<u8>) {
    match item {
        Output::Chunk(c) => (c.filename.to_string(), c.code.as_bytes().to_vec()),
        Output::Asset(a) => {
            let bytes = match &a.source {
                StrOrBytes::Str(s) => s.as_bytes().to_vec(),
                StrOrBytes::Bytes(b) => b.clone(),
            };
            (a.filename.to_string(), bytes)
        }
    }
}

pub fn guess_mime(path: &str) -> String {
    if path.ends_with(".wasm") {
        return "application/wasm".to_string();
    }
    if path.ends_with(".js") || path.ends_with(".mjs") {
        return "application/javascript; charset=utf-8".to_string();
    }
    if path.ends_with(".css") {
        return "text/css; charset=utf-8".to_string();
    }
    if path.ends_with(".svg") {
        return "image/svg+xml".to_string();
    }
    mime_guess::from_path(path)
        .first_or_octet_stream()
        .essence_str()
        .to_string()
}
