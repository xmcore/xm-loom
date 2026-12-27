//! `import.meta.env` 断言与可选链语法规范化器
//!
//! Rolldown / OXC 的静态 `define` 仅匹配裸 `import.meta.env`；当源码书写
//! `(import.meta as any).env`、`(import.meta as unknown as { ... }).env`、
//! `(import.meta as any)?.env` 或 `import.meta?.env` 时会绕过 `define`，
//! 擦除类型后残留原生 `import.meta.env`（在浏览器 ESM 中恒为 `undefined`）。
//! 本模块以词法安全方式将其规整为标准 `import.meta.env`，零误伤字符串、注释与正则。

fn is_ident_cont(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}

fn skip_ws(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

fn skip_comment(bytes: &[u8], i: usize) -> Option<usize> {
    if i + 1 >= bytes.len() || bytes[i] != b'/' {
        return None;
    }
    if bytes[i + 1] == b'/' {
        let mut j = i + 2;
        while j < bytes.len() && bytes[j] != b'\n' {
            j += 1;
        }
        return Some(j);
    }
    if bytes[i + 1] == b'*' {
        let mut j = i + 2;
        while j + 1 < bytes.len() && !(bytes[j] == b'*' && bytes[j + 1] == b'/') {
            j += 1;
        }
        return Some((j + 2).min(bytes.len()));
    }
    None
}

fn scan_string_end(bytes: &[u8], start: usize, quote: u8) -> usize {
    let mut i = start + 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
        } else if bytes[i] == quote {
            return i + 1;
        } else {
            i += 1;
        }
    }
    bytes.len()
}

fn scan_regex_body_end(bytes: &[u8], start: usize) -> Option<usize> {
    let mut i = start + 1;
    let mut in_class = false;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i = (i + 2).min(bytes.len()),
            b'[' => { in_class = true; i += 1; }
            b']' => { in_class = false; i += 1; }
            b'/' if !in_class => {
                i += 1;
                while i < bytes.len() && bytes[i].is_ascii_alphabetic() { i += 1; }
                return Some(i);
            }
            b'\n' | b'\r' => return None,
            _ => i += 1,
        }
    }
    None
}

fn scan_balanced_parens(bytes: &[u8], open_paren: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut i = open_paren;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\'' || b == b'"' {
            i = scan_string_end(bytes, i, b);
            continue;
        }
        if let Some(end) = skip_comment(bytes, i) {
            i = end;
            continue;
        }
        if b == b'(' {
            depth += 1;
        } else if b == b')' {
            depth -= 1;
            if depth == 0 {
                return Some(i + 1);
            }
        }
        i += 1;
    }
    None
}

/// 匹配 `.env` 或 `?.env`（确保 `env` 后不是标识符续字符）
fn match_env_access(bytes: &[u8], start: usize, require_optional: bool) -> Option<usize> {
    let i = skip_ws(bytes, start);
    let after_dot = if i + 1 < bytes.len() && bytes[i] == b'?' && bytes[i + 1] == b'.' {
        i + 2
    } else if !require_optional && i < bytes.len() && bytes[i] == b'.' {
        i + 1
    } else {
        return None;
    };
    let env_start = skip_ws(bytes, after_dot);
    if bytes.get(env_start..env_start + 3) != Some(b"env") {
        return None;
    }
    let env_end = env_start + 3;
    if env_end < bytes.len() && is_ident_cont(bytes[env_end]) {
        return None;
    }
    Some(env_end)
}

fn try_match_paren_import_meta_env(bytes: &[u8], open_paren: usize) -> Option<usize> {
    let i = skip_ws(bytes, open_paren + 1);
    if bytes.get(i..i + 11) != Some(b"import.meta") {
        return None;
    }
    let after_meta = i + 11;
    if after_meta < bytes.len() && is_ident_cont(bytes[after_meta]) {
        return None;
    }
    let next = skip_ws(bytes, after_meta);
    let close_paren = if next < bytes.len() && bytes[next] == b')' {
        next + 1
    } else if bytes.get(next..next + 2) == Some(b"as")
        && bytes.get(next + 2).is_some_and(|&c| !is_ident_cont(c))
    {
        scan_balanced_parens(bytes, open_paren)?
    } else {
        return None;
    };
    match_env_access(bytes, close_paren, false)
}

fn try_match_optional_import_meta_env(bytes: &[u8], start: usize) -> Option<usize> {
    if start > 0 && (is_ident_cont(bytes[start - 1]) || bytes[start - 1] == b'.') {
        return None;
    }
    if bytes.get(start..start + 11) != Some(b"import.meta") {
        return None;
    }
    let after_meta = start + 11;
    if after_meta < bytes.len() && is_ident_cont(bytes[after_meta]) {
        return None;
    }
    match_env_access(bytes, after_meta, true)
}

/// 将绕过 Rolldown `define` 的 `import.meta` 断言/可选链 `.env` 访问规整为 `import.meta.env`
pub fn normalize_import_meta_env(source: &str) -> Option<String> {
    if !source.contains("import.meta") {
        return None;
    }
    let bytes = source.as_bytes();
    let mut out = String::with_capacity(source.len());
    let mut i = 0usize;
    let mut changed = false;
    let mut expect_regex = true;
    let mut tpl_braces: Vec<usize> = Vec::new();
    let mut in_tpl_text = false;

    while i < bytes.len() {
        let b = bytes[i];
        if in_tpl_text {
            if b == b'\\' && i + 1 < bytes.len() {
                out.push_str(&source[i..i + 2]);
                i += 2;
            } else if b == b'`' {
                out.push('`');
                i += 1;
                in_tpl_text = false;
                expect_regex = false;
            } else if b == b'$' && i + 1 < bytes.len() && bytes[i + 1] == b'{' {
                out.push_str("${");
                i += 2;
                tpl_braces.push(1);
                in_tpl_text = false;
                expect_regex = true;
            } else {
                let ch = source[i..].chars().next().unwrap();
                out.push(ch);
                i += ch.len_utf8();
            }
            continue;
        }
        if b == b'\'' || b == b'"' {
            let end = scan_string_end(bytes, i, b);
            out.push_str(&source[i..end]);
            i = end;
            expect_regex = false;
            continue;
        }
        if b == b'`' {
            out.push('`');
            i += 1;
            in_tpl_text = true;
            continue;
        }
        if let Some(end) = skip_comment(bytes, i) {
            out.push_str(&source[i..end]);
            i = end;
            continue;
        }
        if b == b'/' && expect_regex && bytes.get(i + 1) != Some(&b'>') {
            if let Some(end) = scan_regex_body_end(bytes, i) {
                out.push_str(&source[i..end]);
                i = end;
                expect_regex = false;
                continue;
            }
        }
        let matched_end = if b == b'(' {
            try_match_paren_import_meta_env(bytes, i)
        } else if b == b'i' {
            try_match_optional_import_meta_env(bytes, i)
        } else {
            None
        };
        if let Some(end) = matched_end {
            out.push_str("import.meta.env");
            i = end;
            changed = true;
            expect_regex = false;
            continue;
        }
        if let Some(top) = tpl_braces.last_mut() {
            if b == b'{' {
                *top += 1;
            } else if b == b'}' {
                *top -= 1;
                if *top == 0 {
                    tpl_braces.pop();
                    out.push('}');
                    i += 1;
                    in_tpl_text = true;
                    continue;
                }
            }
        }
        if !b.is_ascii_whitespace() {
            expect_regex = matches!(
                b,
                b'=' | b'(' | b'[' | b',' | b':' | b';' | b'!' | b'&' | b'|' | b'?' | b'{' | b'}' | b'>'
            );
        }
        let ch = source[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    if changed { Some(out) } else { None }
}

#[cfg(test)]
mod tests {
    use super::normalize_import_meta_env;

    #[test]
    fn normalizes_cast_and_optional_import_meta_env_preserving_strings_and_hot() {
        let src = r#"
const a = (typeof import.meta !== 'undefined' && (import.meta as any).env) || {};
const b = Boolean((import.meta as any)?.env?.DEV);
const c = (import.meta as unknown as { env?: Record<string, string> }).env?.[key];
const d = (import.meta as ImportMeta & { env?: Record<string, string | undefined> }).env;
const e = import.meta?.env?.VITE_API_DOMAIN;
const f = `${(import.meta as any).env?.MODE}`;
const h = (import.meta as any).hot;
const s = "(import.meta as any).env";
// (import.meta as any).env
"#;
        let out = normalize_import_meta_env(src).expect("应触发规范化");
        assert!(out.contains("&& import.meta.env) || {};"));
        assert!(out.contains("Boolean(import.meta.env?.DEV)"));
        assert!(out.contains("const c = import.meta.env?.[key];"));
        assert!(out.contains("const d = import.meta.env;"));
        assert!(out.contains("const e = import.meta.env?.VITE_API_DOMAIN;"));
        assert!(out.contains("const f = `${import.meta.env?.MODE}`;"));
        assert!(out.contains("const h = (import.meta as any).hot;"));
        assert!(out.contains("const s = \"(import.meta as any).env\";"));
        assert!(out.contains("// (import.meta as any).env"));
    }
}
