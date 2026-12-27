//! 天梭测试编织器 `vi.mock()` 词法扫描与模块导出收集辅助

use crate::aliases::AliasTable;
use regex::Regex;
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::sync::OnceLock;

pub(crate) struct ViMockCall {
    pub start: usize,
    pub end: usize,
    pub spec: String,
    pub factory_src: Option<String>,
}

pub(crate) fn find_vi_mock_calls(src: &str) -> Vec<ViMockCall> {
    let bytes = src.as_bytes();
    let mut res = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if skip_comment_or_string(bytes, &mut i) {
            continue;
        }
        if src[i..].starts_with("vi.mock(") && (i == 0 || !is_ident_byte(bytes[i - 1])) {
            let start = i;
            let open_paren = i + 7;
            if let Some(close_paren) = find_matching_delim(bytes, open_paren, b'(', b')') {
                let inner = &src[open_paren + 1..close_paren];
                if let Some((spec, factory_src)) = parse_mock_args(inner) {
                    res.push(ViMockCall { start, end: close_paren + 1, spec, factory_src });
                }
                i = close_paren + 1;
                continue;
            }
        }
        i += 1;
    }
    res
}

fn parse_mock_args(inner: &str) -> Option<(String, Option<String>)> {
    let trimmed = inner.trim();
    let bytes = trimmed.as_bytes();
    let quote = *bytes.first()?;
    if quote != b'\'' && quote != b'"' {
        return None;
    }
    let mut i = 1usize;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        if bytes[i] == quote {
            break;
        }
        i += 1;
    }
    if i >= bytes.len() {
        return None;
    }
    let spec = trimmed[1..i].to_string();
    let rest = trimmed[i + 1..].trim();
    if let Some(after_comma) = rest.strip_prefix(',') {
        let f = after_comma.trim().trim_end_matches(',').trim();
        if !f.is_empty() {
            return Some((spec, Some(f.to_string())));
        }
    }
    Some((spec, None))
}

fn find_matching_delim(bytes: &[u8], open_idx: usize, open: u8, close: u8) -> Option<usize> {
    let mut i = open_idx + 1;
    let mut depth = 1usize;
    while i < bytes.len() {
        if skip_comment_or_string(bytes, &mut i) {
            continue;
        }
        if bytes[i] == open {
            depth += 1;
        } else if bytes[i] == close {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

fn skip_comment_or_string(bytes: &[u8], i: &mut usize) -> bool {
    let b = bytes[*i];
    if b == b'/' && *i + 1 < bytes.len() {
        if bytes[*i + 1] == b'/' {
            *i += 2;
            while *i < bytes.len() && bytes[*i] != b'\n' { *i += 1; }
            return true;
        }
        if bytes[*i + 1] == b'*' {
            *i += 2;
            while *i + 1 < bytes.len() && !(bytes[*i] == b'*' && bytes[*i + 1] == b'/') { *i += 1; }
            *i = (*i + 2).min(bytes.len());
            return true;
        }
    }
    if b == b'\'' || b == b'"' || b == b'`' {
        let q = b;
        *i += 1;
        while *i < bytes.len() {
            if bytes[*i] == b'\\' { *i += 2; continue; }
            if bytes[*i] == q { *i += 1; break; }
            *i += 1;
        }
        return true;
    }
    false
}

pub(crate) fn collect_factory_keys(factory_src: &str, out: &mut BTreeSet<String>) {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"(?m)(?:^|[{,\s])([A-Za-z_$][A-Za-z0-9_$]*)\s*(?::|\()").unwrap());
    for cap in re.captures_iter(factory_src) {
        if let Some(m) = cap.get(1) {
            let k = m.as_str();
            if !matches!(k, "async" | "function" | "return" | "const" | "let" | "var" | "if" | "else" | "for" | "while" | "new" | "await" | "typeof" | "default") {
                out.insert(k.to_string());
            }
        }
    }
}

pub(crate) fn collect_imported_names(src: &str, spec: &str, out: &mut BTreeSet<String>) {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"import\s+(?:type\s+)?\{([^}]+)\}\s+from\s+['\x22]([^'\x22]+)['\x22]").unwrap());
    for cap in re.captures_iter(src) {
        if cap.get(2).map(|m| m.as_str()) == Some(spec) {
            for part in cap[1].split(',') {
                let raw = part.trim().trim_start_matches("type ").trim();
                let orig = raw.split(" as ").next().unwrap_or("").trim();
                if is_valid_js_ident(orig) {
                    out.insert(orig.to_string());
                }
            }
        }
    }
}

pub(crate) fn collect_module_exports(
    path: &Path,
    aliases: &AliasTable,
    project_dir: &Path,
    out: &mut BTreeSet<String>,
    depth: usize,
) {
    if depth > 2 {
        return;
    }
    let Ok(code) = fs::read_to_string(path) else { return; };
    static DECL_RE: OnceLock<Regex> = OnceLock::new();
    static BRACE_RE: OnceLock<Regex> = OnceLock::new();
    static STAR_RE: OnceLock<Regex> = OnceLock::new();

    let decl_re = DECL_RE.get_or_init(|| {
        Regex::new(r"(?m)^\s*export\s+(?:declare\s+)?(?:async\s+)?(?:function\*?|const|let|var|class|enum)\s+([A-Za-z_$][A-Za-z0-9_$]*)").unwrap()
    });
    for cap in decl_re.captures_iter(&code) {
        out.insert(cap[1].to_string());
    }
    let brace_re = BRACE_RE.get_or_init(|| Regex::new(r"export\s+\{([^}]+)\}").unwrap());
    for cap in brace_re.captures_iter(&code) {
        for part in cap[1].split(',') {
            let clean = part.trim();
            if clean.starts_with("type ") { continue; }
            let exported = clean.split(" as ").last().unwrap_or("").trim();
            if is_valid_js_ident(exported) && exported != "default" {
                out.insert(exported.to_string());
            }
        }
    }
    let star_re = STAR_RE.get_or_init(|| Regex::new(r#"export\s+\*\s+from\s+['"]([^'"]+)['"]"#).unwrap());
    let imp = path.to_string_lossy().to_string();
    for cap in star_re.captures_iter(&code) {
        if let Some(sub) = aliases.resolve_relative(&cap[1], Some(&imp), project_dir) {
            collect_module_exports(&sub, aliases, project_dir, out, depth + 1);
        }
    }
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}

pub(crate) fn is_valid_js_ident(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else { return false; };
    if !(first.is_ascii_alphabetic() || first == '_' || first == '$') {
        return false;
    }
    if matches!(
        s,
        "break" | "case" | "catch" | "class" | "const" | "continue" | "debugger" | "default"
            | "delete" | "do" | "else" | "export" | "extends" | "false" | "finally" | "for"
            | "function" | "if" | "import" | "in" | "instanceof" | "new" | "null" | "return"
            | "super" | "switch" | "this" | "throw" | "true" | "try" | "typeof" | "var"
            | "void" | "while" | "with" | "yield" | "let" | "static" | "enum" | "await"
    ) {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
}
