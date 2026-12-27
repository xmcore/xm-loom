//! 纯 Rust 按需 Iconify 图标 CSS 编译器（替代 `packages/toolchain/css/src/icons.mjs`）

use serde_json::Value;
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

fn collection_cache() -> &'static Mutex<HashMap<String, Option<Arc<Value>>>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Option<Arc<Value>>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn compiled_rule_cache() -> &'static Mutex<HashMap<String, String>> {
    static CACHE: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 将按需提取的图标类名（如 `i-carbon-dashboard`）编译为纯 CSS Mask 规则（进程级常驻内存缓存）
pub fn compile_icons_css(icon_classes: &[String], monorepo_root: &Path) -> String {
    let mut out = String::new();
    let unique: BTreeSet<&str> = icon_classes.iter().map(String::as_str).collect();

    for cls in unique {
        if let Some(hit) = compiled_rule_cache().lock().unwrap().get(cls) {
            out.push_str(hit);
            continue;
        }
        let Some(rest) = cls.strip_prefix("i-") else { continue };
        let Some((collection, name)) = rest.split_once('-') else { continue };
        if collection.is_empty() || name.is_empty() {
            continue;
        }
        let data = {
            let mut guard = collection_cache().lock().unwrap();
            guard
                .entry(collection.to_string())
                .or_insert_with(|| load_collection_json(collection, monorepo_root).map(Arc::new))
                .clone()
        };
        let Some(json) = data.as_ref() else { continue };
        let Some((body, width, height)) = resolve_icon(json, name) else { continue };

        let svg = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {width} {height}\">{body}</svg>"
        );
        let encoded = encode_uri_component(&svg);
        let escaped_cls = escape_css_ident(cls);
        let rule = format!(
            ".{escaped_cls}{{--xm-icon:url(\"data:image/svg+xml;utf8,{encoded}\");-webkit-mask:var(--xm-icon) no-repeat;mask:var(--xm-icon) no-repeat;-webkit-mask-size:100% 100%;mask-size:100% 100%;background-color:currentColor;display:inline-block;vertical-align:middle;width:1.2em;height:1.2em;}}"
        );
        compiled_rule_cache().lock().unwrap().insert(cls.to_string(), rule.clone());
        out.push_str(&rule);
    }
    out
}

fn load_collection_json(collection: &str, monorepo_root: &Path) -> Option<Value> {
    let direct = monorepo_root
        .join("node_modules/@iconify-json")
        .join(collection)
        .join("icons.json");
    if direct.is_file() {
        return read_json(&direct);
    }
    let pnpm_dir = monorepo_root.join("node_modules/.pnpm");
    let prefix = format!("@iconify-json+{collection}@");
    if let Ok(entries) = fs::read_dir(&pnpm_dir) {
        let mut candidates: Vec<PathBuf> = entries
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with(&prefix))
            .map(|e| {
                e.path()
                    .join("node_modules/@iconify-json")
                    .join(collection)
                    .join("icons.json")
            })
            .filter(|p| p.is_file())
            .collect();
        candidates.sort();
        if let Some(best) = candidates.pop() {
            return read_json(&best);
        }
    }
    None
}

fn read_json(path: &Path) -> Option<Value> {
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

fn resolve_icon(data: &Value, name: &str) -> Option<(String, u64, u64)> {
    let default_w = data.get("width").and_then(Value::as_u64).unwrap_or(32);
    let default_h = data.get("height").and_then(Value::as_u64).unwrap_or(32);

    if let Some(icon) = data.get("icons").and_then(|v| v.get(name)) {
        let body = icon.get("body")?.as_str()?.to_string();
        let w = icon.get("width").and_then(Value::as_u64).unwrap_or(default_w);
        let h = icon.get("height").and_then(Value::as_u64).unwrap_or(default_h);
        return Some((body, w, h));
    }

    let mut visited = BTreeSet::new();
    visited.insert(name.to_string());
    let mut cur_name = name.to_string();
    let mut override_w = None;
    let mut override_h = None;

    while let Some(alias) = data.get("aliases").and_then(|v| v.get(&cur_name)) {
        if override_w.is_none() {
            override_w = alias.get("width").and_then(Value::as_u64);
        }
        if override_h.is_none() {
            override_h = alias.get("height").and_then(Value::as_u64);
        }
        let Some(parent) = alias.get("parent").and_then(Value::as_str) else { break };
        if let Some(icon) = data.get("icons").and_then(|v| v.get(parent)) {
            let body = icon.get("body")?.as_str()?.to_string();
            let w = override_w
                .or_else(|| icon.get("width").and_then(Value::as_u64))
                .unwrap_or(default_w);
            let h = override_h
                .or_else(|| icon.get("height").and_then(Value::as_u64))
                .unwrap_or(default_h);
            return Some((body, w, h));
        }
        if !visited.insert(parent.to_string()) {
            break;
        }
        cur_name = parent.to_string();
    }
    None
}

fn escape_css_ident(ident: &str) -> String {
    let mut out = String::with_capacity(ident.len() + 4);
    for ch in ident.chars() {
        if matches!(ch, ':' | '/' | '[' | ']' | '.' | '%') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

fn encode_uri_component(input: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(input.len() * 2);
    for &b in input.as_bytes() {
        let keep = b.is_ascii_alphanumeric()
            || matches!(b, b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')');
        if keep {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0f) as usize] as char);
        }
    }
    out
}

/// 读取静态 `.css` 文件并递归展开相对 `@import "..."` 样式依赖
pub fn read_css_with_inline_imports(path: &Path, depth: u8) -> std::io::Result<String> {
    if depth > 6 {
        return Ok(String::new());
    }
    let raw = fs::read_to_string(path)?;
    let base_dir = path.parent().unwrap_or_else(|| Path::new("."));
    let mut out = String::with_capacity(raw.len());
    for line in raw.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("@import") {
            let clean = rest
                .trim()
                .trim_end_matches(';')
                .trim()
                .trim_start_matches("url(")
                .trim_end_matches(')')
                .trim()
                .trim_matches('"')
                .trim_matches('\'');
            if !clean.starts_with("http") && !clean.starts_with("data:") && !clean.is_empty() {
                if let Ok(nested) = read_css_with_inline_imports(&base_dir.join(clean), depth + 1) {
                    out.push_str(&nested);
                    out.push('\n');
                    continue;
                }
            }
        }
        out.push_str(line);
        out.push('\n');
    }
    Ok(out)
}

/// 纯 Rust CSS Modules 局部作用域编译器：将 `.className` 局部哈希化并生成 `export default { ... }`
pub fn compile_css_module(module_path: &Path, css_text: &str) -> (String, String) {
    let hash = &blake3::hash(module_path.to_string_lossy().as_bytes()).to_hex()[..6];
    let mut map = std::collections::BTreeMap::<String, String>::new();
    let bytes = css_text.as_bytes();
    let mut out = String::with_capacity(css_text.len() + 128);
    let mut i = 0usize;
    let mut brace_depth = 0i32;
    let mut in_comment = false;

    while i < bytes.len() {
        let b = bytes[i];
        if in_comment {
            if b == b'*' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                out.push_str("*/");
                in_comment = false;
                i += 2;
                continue;
            }
            out.push(b as char);
            i += 1;
            continue;
        }
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            out.push_str("/*");
            in_comment = true;
            i += 2;
            continue;
        }
        if b == b'{' {
            brace_depth += 1;
            out.push('{');
            i += 1;
            continue;
        }
        if b == b'}' {
            brace_depth = (brace_depth - 1).max(0);
            out.push('}');
            i += 1;
            continue;
        }
        // 顶层选择器上下文（或 @media/@supports 内的选择器）中替换 `.class-name`
        if b == b'.' && brace_depth <= 1 && i + 1 < bytes.len() {
            let prev_is_digit = i > 0 && bytes[i - 1].is_ascii_digit();
            let next = bytes[i + 1];
            let starts_ident = next.is_ascii_alphabetic() || next == b'_' || next == b'-';
            if !prev_is_digit && starts_ident && !is_inside_declaration(&out) {
                let mut end = i + 1;
                while end < bytes.len()
                    && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_' || bytes[end] == b'-')
                {
                    end += 1;
                }
                let raw_name = &css_text[i + 1..end];
                let scoped = format!("{raw_name}_{hash}");
                map.entry(raw_name.to_string()).or_insert_with(|| scoped.clone());
                out.push('.');
                out.push_str(&scoped);
                i = end;
                continue;
            }
        }
        let ch = css_text[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    let json_map = serde_json::to_string(&map).unwrap_or_else(|_| "{}".to_string());
    (out, format!("export default {json_map};"))
}

fn is_inside_declaration(prefix: &str) -> bool {
    let last_open = prefix.rfind('{');
    let last_close = prefix.rfind('}');
    let last_semi = prefix.rfind(';');
    let last_colon = prefix.rfind(':');
    match (last_open, last_colon) {
        (Some(o), Some(c)) if c > o => {
            let boundary = last_close.max(last_semi).unwrap_or(0);
            c > boundary && !prefix[o..c].trim().is_empty()
        }
        _ => false,
    }
}
