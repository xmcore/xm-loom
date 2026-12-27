//! 零外部依赖纯 Rust 敏感字符串密态保护、工程规则裁判与模块导入提取（供 WASM 真机直跑）

/// 示例保留明文占位路由（演示跳过保护规则）
const HONEYPOT_TRAPS: &[&str] = &[
    "/api/v1/demo/honeypot-trap",
];

/// 行业通用默认敏感字段与加密算法标识
const SENSITIVE_KEYS: &[&str] = &[
    "AES-GCM",
    "PBKDF2",
    "HMAC",
    "ECDH",
    "access_token",
    "refresh_token",
    "X-Session-Id",
];

pub struct RuleDiag {
    pub line: usize,
    pub col: usize,
    pub severity: &'static str,
    pub engine: &'static str,
    pub code: &'static str,
    pub message: String,
    pub fix: String,
}

/// 将 API 路由与高敏词转为随机 XOR + 噪声自解码 IIFE，跳过示例占位路由
pub fn protect_strings_wasm(code: &str) -> (String, usize, usize) {
    let bytes = code.as_bytes();
    let mut out = String::with_capacity(code.len() + 128);
    let mut last = 0usize;
    let mut protected = 0usize;
    let mut honeypots = 0usize;
    let mut i = 0usize;
    let mut rng: u64 = 0x9e37_79b9_7f4a_7c15 ^ (code.len() as u64);

    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\'' || b == b'"' {
            let start = i;
            i += 1;
            let mut has_esc = false;
            while i < bytes.len() && bytes[i] != b {
                if bytes[i] == b'\\' {
                    has_esc = true;
                    i += 2;
                    continue;
                }
                i += 1;
            }
            if i < bytes.len() && bytes[i] == b {
                let end = i + 1;
                let inner = &code[start + 1..i];
                if !has_esc {
                    if HONEYPOT_TRAPS.contains(&inner) {
                        honeypots += 1;
                    } else if is_sensitive_literal(inner) && safe_slot(bytes, start, end) {
                        out.push_str(&code[last..start]);
                        out.push_str(&encode_iife(inner, &mut rng));
                        last = end;
                        protected += 1;
                    }
                }
                i = end;
                continue;
            }
        }
        i += 1;
    }

    if protected == 0 {
        return (code.to_string(), 0, honeypots);
    }
    out.push_str(&code[last..]);
    (out, protected, honeypots)
}

fn is_sensitive_literal(s: &str) -> bool {
    if SENSITIVE_KEYS.contains(&s) {
        return true;
    }
    (s.starts_with("/api/") || s.starts_with("/v1/"))
        && s.len() >= 6
        && s.len() <= 120
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.' | b'?' | b'=' | b'&'))
}

fn safe_slot(bytes: &[u8], start: usize, end: usize) -> bool {
    let mut a = end;
    while a < bytes.len() && bytes[a].is_ascii_whitespace() {
        a += 1;
    }
    if a < bytes.len() && bytes[a] == b':' {
        return false;
    }
    let mut b = start;
    while b > 0 && bytes[b - 1].is_ascii_whitespace() {
        b -= 1;
    }
    let pre = &bytes[b.saturating_sub(6)..b];
    !(pre.ends_with(b"from") || pre.ends_with(b"import"))
}

fn encode_iife(plain: &str, rng: &mut u64) -> String {
    let key = ((next_u64(rng) % 253) + 1) as u16;
    let mut arr = Vec::with_capacity(plain.encode_utf16().count() * 2 + 1);
    for u in plain.encode_utf16() {
        arr.push((next_u64(rng) % 256) as u16);
        arr.push(u ^ key);
    }
    arr.push((next_u64(rng) % 256) as u16);
    let body = arr.iter().map(u16::to_string).collect::<Vec<_>>().join(",");
    format!("(function(){{var k={key},a=[{body}],r=[];for(var i=1;i<a.length-1;i+=2)r.push(String.fromCharCode(a[i]^k));return r.join(\"\")}})()")
}

fn next_u64(s: &mut u64) -> u64 {
    *s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    *s >> 32
}

/// 工程规范静态裁判（原生标签 / Emoji / 300 行红线）
pub fn inspect_iron_rules(source: &str) -> Vec<RuleDiag> {
    let mut out = Vec::new();
    let lines = source.lines().count();
    if lines > 300 {
        out.push(RuleDiag {
            line: 301,
            col: 1,
            severity: "warning",
            engine: "loom-rule",
            code: "LOOM_FILE_OVER_300_LINES",
            message: format!("文件共 {lines} 行，超出单文件 300 行建议上限"),
            fix: "建议按模块化规范拆分入口 + Hook + 子组件".to_string(),
        });
    }
    for (idx, line) in source.lines().enumerate() {
        let ln = idx + 1;
        let t = line.trim();
        if t.starts_with("//") || t.starts_with('*') {
            continue;
        }
        if line.contains("<select") && !line.contains("<Select") {
            out.push(RuleDiag {
                line: ln,
                col: 1,
                severity: "error",
                engine: "loom-rule",
                code: "LOOM_FORBIDDEN_NATIVE_SELECT",
                message: "禁止手写原生 <select> 标签".to_string(),
                fix: "替换为 @xmcore/ui 的 <Select value={...} onChange={...} options={...} />".to_string(),
            });
        }
        if line.contains("<input") && line.contains("checkbox") {
            out.push(RuleDiag {
                line: ln,
                col: 1,
                severity: "error",
                engine: "loom-rule",
                code: "LOOM_FORBIDDEN_NATIVE_CHECKBOX",
                message: "禁止手写原生 checkbox".to_string(),
                fix: "替换为 @xmcore/ui 的 <Checkbox checked={...} onChange={...} />".to_string(),
            });
        }
        if let Some(ch) = line.chars().find(|&c| {
            let u = c as u32;
            (0x1F300..=0x1FAFF).contains(&u) || (0x2600..=0x26FF).contains(&u)
        }) {
            out.push(RuleDiag {
                line: ln,
                col: 1,
                severity: "warning",
                engine: "loom-rule",
                code: "LOOM_FORBIDDEN_EMOJI",
                message: format!("不建议在界面文案中使用 Emoji 字符 '{ch}'"),
                fix: "替换为 @xmcore/css 图标类名（如 i-carbon-* / i-ri-*）".to_string(),
            });
        }
    }
    out
}

/// 从 ESM 源码中快速提取 `import ... from '...'` 依赖说明符
pub fn extract_import_specifiers(source: &str) -> Vec<String> {
    let mut specs = Vec::new();
    for line in source.lines() {
        let t = line.trim();
        if !t.starts_with("import ") {
            continue;
        }
        let target = if let Some(idx) = t.find(" from ") {
            t[idx + 6..].trim()
        } else {
            t[7..].trim()
        };
        let quote = target.bytes().next().unwrap_or(0);
        if quote == b'\'' || quote == b'"' {
            if let Some(end) = target[1..].find(quote as char) {
                let s = &target[1..1 + end];
                if !s.is_empty() && !specs.iter().any(|x| x == s) {
                    specs.push(s.to_string());
                }
            }
        }
    }
    specs
}
