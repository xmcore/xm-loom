//! 纯 Rust `import.meta.glob` 静态展开器（100% 兼容 Vite 懒加载与 eager 语义）

use regex::Regex;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::OnceLock;

fn import_meta_url_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"new\s+URL\s*\(\s*['"]([^'"]+)['"]\s*,\s*import\.meta\.url\s*\)"#).unwrap()
    })
}

/// 纯 Rust 重写 `new URL('./foo.wasm', import.meta.url)`：自动收集并哈希落盘静态资产（兼容 wasm-bindgen 等）
pub fn rewrite_import_meta_urls(
    source: &str,
    module_path: &Path,
    base_url: &str,
    security_mode: bool,
    emitted: &mut BTreeMap<String, Vec<u8>>,
) -> Option<String> {
    if !source.contains("import.meta.url") || !source.contains("new URL") {
        return None;
    }
    let base_dir = module_path.parent()?;
    let mut changed = false;

    let replaced = import_meta_url_re().replace_all(source, |caps: &regex::Captures| {
        let raw_rel = caps.get(1).map(|m| m.as_str()).unwrap_or("");
        if raw_rel.is_empty()
            || raw_rel.starts_with("http://")
            || raw_rel.starts_with("https://")
            || raw_rel.starts_with("data:")
            || raw_rel.starts_with('/')
        {
            return caps[0].to_string();
        }
        let target = base_dir.join(raw_rel);
        let Ok(bytes) = fs::read(&target) else {
            return caps[0].to_string();
        };
        let hash = &blake3::hash(&bytes).to_hex()[..8];
        let stem = target.file_stem().and_then(|s| s.to_str()).unwrap_or("asset");
        let ext = target.extension().and_then(|s| s.to_str()).unwrap_or("bin");
        let rel_out = if security_mode {
            format!("assets/a-{hash}.{ext}")
        } else {
            format!("assets/{stem}-{hash}.{ext}")
        };
        emitted.insert(rel_out.clone(), bytes);
        changed = true;
        let resolved_url = format!("{base_url}{rel_out}");
        let url_json = serde_json::to_string(&resolved_url).unwrap_or_else(|_| "\"/\"".into());
        format!("new URL({url_json}, import.meta.url)")
    });

    if changed { Some(replaced.into_owned()) } else { None }
}

fn glob_call_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r#"import\.meta\.glob(?:\s*<[^>]*>)?\s*\(\s*['"]([^'"]+)['"]\s*(?:,\s*\{([^}]*)\}\s*)?\)"#,
        )
        .unwrap()
    })
}

/// 将模块中的 `import.meta.glob('./logos/*.ts', { eager: false })` 静态展开为标准 ESM 对象
pub fn expand_import_meta_glob(source: &str, module_path: &Path) -> Option<String> {
    if !source.contains("import.meta.glob") {
        return None;
    }
    let base_dir = module_path.parent()?;
    let mut eager_imports = Vec::new();
    let mut eager_idx = 0usize;
    let mut changed = false;

    let replaced = glob_call_re().replace_all(source, |caps: &regex::Captures| {
        let pattern = caps.get(1).map(|m| m.as_str()).unwrap_or("");
        let opts = caps.get(2).map(|m| m.as_str()).unwrap_or("");
        let is_eager = opts.contains("eager") && opts.contains("true");

        let matched = match_relative_glob(base_dir, pattern);
        changed = true;
        let mut entries = Vec::with_capacity(matched.len());
        for rel in matched {
            let key_json = serde_json::to_string(&rel).unwrap_or_else(|_| "\"\"".into());
            if is_eager {
                let ident = format!("__loom_glob_{eager_idx}");
                eager_idx += 1;
                eager_imports.push(format!("import * as {ident} from {key_json};"));
                entries.push(format!("{key_json}: {ident}"));
            } else {
                entries.push(format!("{key_json}: () => import({key_json})"));
            }
        }
        format!("{{{}}}", entries.join(", "))
    });

    if !changed {
        return None;
    }
    if eager_imports.is_empty() {
        Some(replaced.into_owned())
    } else {
        Some(format!("{}\n{}", eager_imports.join("\n"), replaced))
    }
}

/// 支持 `./dir/*.ext`、相对单层与递归 `**/*.ext` 文件匹配并按字母稳定排序
fn match_relative_glob(base_dir: &Path, pattern: &str) -> Vec<String> {
    let clean = pattern.replace('\\', "/");
    let (prefix_dir, file_pat) = match clean.rsplit_once('/') {
        Some((d, f)) => (d, f),
        None => (".", clean.as_str()),
    };
    let recursive = prefix_dir.ends_with("**");
    let real_dir_rel = if recursive {
        prefix_dir.trim_end_matches("**").trim_end_matches('/')
    } else {
        prefix_dir
    };
    let search_dir = base_dir.join(if real_dir_rel.is_empty() { "." } else { real_dir_rel });
    if !search_dir.is_dir() {
        return Vec::new();
    }

    let mut out = Vec::new();
    if recursive {
        for entry in walkdir::WalkDir::new(&search_dir).into_iter().flatten() {
            if !entry.file_type().is_file() {
                continue;
            }
            let fname_os = entry.file_name();
            let fname = fname_os.to_string_lossy();
            if wildcard_match(file_pat, &fname) {
                if let Ok(rel) = entry.path().strip_prefix(base_dir) {
                    let s = rel.to_string_lossy().replace('\\', "/");
                    out.push(if s.starts_with("./") { s } else { format!("./{s}") });
                }
            }
        }
    } else if let Ok(entries) = fs::read_dir(&search_dir) {
        for entry in entries.flatten() {
            if !entry.path().is_file() {
                continue;
            }
            let fname_os = entry.file_name();
            let fname = fname_os.to_string_lossy();
            if wildcard_match(file_pat, &fname) {
                let rel_prefix = prefix_dir.trim_end_matches('/');
                out.push(format!("{rel_prefix}/{fname}"));
            }
        }
    }
    out.sort();
    out
}

fn wildcard_match(pat: &str, text: &str) -> bool {
    if pat == "*" {
        return true;
    }
    if let Some((pre, suf)) = pat.split_once('*') {
        return text.starts_with(pre) && text.ends_with(suf) && text.len() >= pre.len() + suf.len();
    }
    pat == text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcard_matches_ts_files() {
        assert!(wildcard_match("*.ts", "qore.ts"));
        assert!(!wildcard_match("*.ts", "qore.tsx"));
        assert!(wildcard_match("logo-*.svg", "logo-loom.svg"));
    }
}
