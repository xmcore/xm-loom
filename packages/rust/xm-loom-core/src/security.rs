//! 纯 Rust 生产安全保护引擎：敏感字符串密态保护 + 诱捕占位白名单
//!
//! 开源版内置行业通用默认词表与纯 Rust XOR + 交错噪声自解码 IIFE 编码器，
//! 业务方可通过外部配置扩展私有敏感词表与蜜罐路由。

use regex::Regex;
use std::collections::HashSet;
use std::sync::OnceLock;

/// 示例保留明文占位路径（演示密态跳过规则；实际私有蜜罐请通过业务侧私有配置注入）
const HONEYPOT_CLEARTEXT_TRAPS: &[&str] = &[
    "/api/v1/demo/honeypot-trap",
];

/// 通用安全敏感词默认集合（行业通用加密算法与凭证字段标识）
const SENSITIVE_STRINGS: &[&str] = &[
    "AES-GCM",
    "PBKDF2",
    "HMAC",
    "ECDH",
    "P-256",
    "application/octet-stream",
    "X-Session-Id",
    "access_token",
    "refresh_token",
];

fn sensitive_set() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    SET.get_or_init(|| {
        SENSITIVE_STRINGS
            .iter()
            .copied()
            .filter(|s| !HONEYPOT_CLEARTEXT_TRAPS.contains(s))
            .collect()
    })
}

fn api_route_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^/(?:api|v1)/[a-zA-Z0-9_\-/.?=&]{3,120}$").unwrap())
}

/// 入口反调试注入钩子（开源版默认不强依赖私有运行时包，由业务项目按需在入口集成）
pub fn maybe_inject_anti_debug(_id: &str, _code: &str) -> Option<String> {
    None
}

/// 将敏感字符串字面量替换为随机 XOR + 交错噪声自解码 IIFE（严格跳过 JSON.parse 区域与对象键名）
pub fn protect_sensitive_strings(code: &str, seed_salt: &str) -> (String, usize) {
    let protected_regions = find_json_parse_regions(code);
    let bytes = code.as_bytes();
    let mut out = String::with_capacity(code.len() + 256);
    let mut last = 0usize;
    let mut replaced = 0usize;
    let mut i = 0usize;
    let mut rng_state = blake3::hash(seed_salt.as_bytes()).as_bytes()[0] as u64 | 1;

    while i < bytes.len() {
        let b = bytes[i];
        if b == b'/' && i + 1 < bytes.len() {
            if bytes[i + 1] == b'/' {
                i += 2;
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            if bytes[i + 1] == b'*' {
                i += 2;
                while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(bytes.len());
                continue;
            }
        }
        if b == b'`' {
            i += 1;
            let mut depth = 0usize;
            while i < bytes.len() {
                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    i += 2;
                    continue;
                }
                if bytes[i] == b'$' && i + 1 < bytes.len() && bytes[i + 1] == b'{' {
                    depth += 1;
                    i += 2;
                    continue;
                }
                if depth > 0 {
                    if bytes[i] == b'{' {
                        depth += 1;
                    } else if bytes[i] == b'}' {
                        depth -= 1;
                    }
                    i += 1;
                    continue;
                }
                if bytes[i] == b'`' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        if b == b'\'' || b == b'"' {
            let start = i;
            let quote = b;
            i += 1;
            let mut escaped = false;
            let mut has_escape = false;
            while i < bytes.len() {
                if escaped {
                    escaped = false;
                    i += 1;
                    continue;
                }
                if bytes[i] == b'\\' {
                    escaped = true;
                    has_escape = true;
                    i += 1;
                    continue;
                }
                if bytes[i] == quote {
                    break;
                }
                i += 1;
            }
            if i < bytes.len() && bytes[i] == quote {
                let end = i + 1;
                let inner = &code[start + 1..i];
                if !has_escape
                    && should_protect(inner)
                    && !in_regions(start, &protected_regions)
                    && is_safe_expression_slot(bytes, start, end)
                {
                    out.push_str(&code[last..start]);
                    out.push_str(&encode_string_as_iife(inner, &mut rng_state));
                    last = end;
                    replaced += 1;
                }
                i = end;
                continue;
            }
        }
        i += 1;
    }

    if replaced == 0 {
        return (code.to_string(), 0);
    }
    out.push_str(&code[last..]);
    (out, replaced)
}

fn should_protect(val: &str) -> bool {
    if val.len() < 4 || HONEYPOT_CLEARTEXT_TRAPS.contains(&val) {
        return false;
    }
    sensitive_set().contains(val) || api_route_re().is_match(val)
}

fn is_safe_expression_slot(bytes: &[u8], start: usize, end: usize) -> bool {
    let mut after = end;
    while after < bytes.len() && bytes[after].is_ascii_whitespace() {
        after += 1;
    }
    if after < bytes.len() && bytes[after] == b':' {
        return false;
    }
    let mut before = start;
    while before > 0 && bytes[before - 1].is_ascii_whitespace() {
        before -= 1;
    }
    let prefix = &bytes[before.saturating_sub(8)..before];
    if prefix.ends_with(b"from") || prefix.ends_with(b"import") || prefix.ends_with(b"case") {
        return false;
    }
    true
}

fn find_json_parse_regions(code: &str) -> Vec<(usize, usize)> {
    let mut regions = Vec::new();
    let bytes = code.as_bytes();
    let mut from = 0usize;
    while let Some(pos) = code[from..].find("JSON.parse(") {
        let mut i = from + pos + 11;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || (bytes[i] != b'\'' && bytes[i] != b'"') {
            from += pos + 1;
            continue;
        }
        let quote = bytes[i];
        let region_start = i;
        i += 1;
        while i < bytes.len() {
            if bytes[i] == b'\\' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if bytes[i] == quote {
                regions.push((region_start, i + 1));
                break;
            }
            i += 1;
        }
        from = (i + 1).min(bytes.len());
    }
    regions
}

fn in_regions(idx: usize, regions: &[(usize, usize)]) -> bool {
    regions.iter().any(|&(s, e)| idx >= s && idx < e)
}

fn next_rand(state: &mut u64) -> u64 {
    *state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    *state >> 32
}

/// 自解码 XOR + 交错噪声 IIFE 编码器
pub fn encode_string_as_iife(plain: &str, rng: &mut u64) -> String {
    let key = ((next_rand(rng) % 253) + 1) as u16;
    let mut nums = Vec::with_capacity(plain.encode_utf16().count() * 2 + 1);
    for unit in plain.encode_utf16() {
        nums.push((next_rand(rng) % 256) as u16);
        nums.push(unit ^ key);
    }
    nums.push((next_rand(rng) % 256) as u16);
    let arr = nums
        .iter()
        .map(u16::to_string)
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "(function(){{var k={key},a=[{arr}],r=[];for(var i=1;i<a.length-1;i+=2)r.push(String.fromCharCode(a[i]^k));return r.join(\"\")}})()"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_placeholder_traps_and_encrypts_api_routes() {
        let code = r#"const a = "/api/v1/account/profile"; const trap = "/api/v1/demo/honeypot-trap"; const j = JSON.parse('{"u":"/api/v1/items/list"}'); const tpl = `demo "/api/v1/items/detail"`;"#;
        let (out, count) = protect_sensitive_strings(code, "test");
        assert_eq!(count, 1);
        assert!(!out.contains("const a = \"/api/v1/account/profile\""));
        assert!(out.contains("/api/v1/demo/honeypot-trap"));
        assert!(out.contains(r#"JSON.parse('{"u":"/api/v1/items/list"}')"#));
        assert!(out.contains(r#"`demo "/api/v1/items/detail"`"#));
    }
}
