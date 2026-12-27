//! `xm-loom-wasm` — 天梭纯 Rust 零外部胶水 WASM 真机编织内核
//!
//! 对外提供纯 C-ABI 导出，供浏览器沙盒与 Node.js 直接运行：
//! - `loom_weave_utf8`：单趟完成 Qore JSX 编译 + `@xmcore/css` 原子提取 + 敏感串保护 + 依赖图提取 + 规则诊断

mod protect;

use protect::{extract_import_specifiers, inspect_iron_rules, protect_strings_wasm, RuleDiag};
use qore_compiler::{compile_qore_with_diagnostics, CompileQoreOptions};
use std::alloc::{alloc, dealloc, Layout};
use std::cell::RefCell;
use std::slice;
use xm_css_core::compile_source as compile_css;

thread_local! {
    static LAST_RESULT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn diag_to_json(d: &RuleDiag) -> String {
    format!(
        r#"{{"line":{},"col":{},"severity":"{}","engine":"{}","code":"{}","message":"{}","fix":"{}"}}"#,
        d.line,
        d.col,
        d.severity,
        d.engine,
        d.code,
        json_escape(&d.message),
        json_escape(&d.fix),
    )
}

/// 单趟全链路编织：一次输出编译后 JS、安全密态 JS、提取 CSS、图标清单、导入依赖与全量 AI 诊断
pub fn weave_source_json(source: &str) -> String {
    let opts = CompileQoreOptions {
        filename: "Playground.tsx".to_string(),
        runtime_module: "@xmcore/qore-dom".to_string(),
        signals_module: "@xmcore/qore-signals".to_string(),
        memoize_slots: true,
        strip_types: true,
    };

    let mut all_diags: Vec<RuleDiag> = Vec::new();
    let (compiled_js, compile_err) = match compile_qore_with_diagnostics(source, &opts) {
        Ok(res) => {
            for d in res.diagnostics {
                all_diags.push(RuleDiag {
                    line: d.line,
                    col: 1,
                    severity: d.severity,
                    engine: "qore",
                    code: d.code,
                    message: d.message,
                    fix: d.repair_hint.to_string(),
                });
            }
            (res.code, String::new())
        }
        Err(err) => (String::new(), err),
    };

    let css_res = compile_css(source);
    for d in css_res.diagnostics {
        all_diags.push(RuleDiag {
            line: d.line,
            col: d.col,
            severity: d.severity.as_str(),
            engine: "xm-css",
            code: d.code,
            message: d.message,
            fix: d.fix_suggestion,
        });
    }
    all_diags.extend(inspect_iron_rules(source));

    let (protected_js, protected_count, honeypot_count) = protect_strings_wasm(&compiled_js);
    let imports = extract_import_specifiers(source);
    let error_count = all_diags.iter().filter(|d| d.severity == "error").count();

    let diags_json = all_diags.iter().map(diag_to_json).collect::<Vec<_>>().join(",");
    let icons_json = css_res
        .icons
        .iter()
        .map(|i| format!("\"{}\"", json_escape(i)))
        .collect::<Vec<_>>()
        .join(",");
    let imports_json = imports
        .iter()
        .map(|i| format!("\"{}\"", json_escape(i)))
        .collect::<Vec<_>>()
        .join(",");

    format!(
        r#"{{"ok":{},"errorCount":{},"warningCount":{},"rawBytes":{},"compiledBytes":{},"protectedBytes":{},"cssBytes":{},"cssClasses":{},"stringsProtected":{},"honeypotsPreserved":{},"compileError":"{}","compiledJs":"{}","protectedJs":"{}","css":"{}","icons":[{}],"imports":[{}],"diagnostics":[{}]}}"#,
        error_count == 0 && compile_err.is_empty(),
        error_count,
        all_diags.len() - error_count,
        source.len(),
        compiled_js.len(),
        protected_js.len(),
        css_res.css.len(),
        css_res.extracted_count,
        protected_count,
        honeypot_count,
        json_escape(&compile_err),
        json_escape(&compiled_js),
        json_escape(&protected_js),
        json_escape(&css_res.css),
        icons_json,
        imports_json,
        diags_json
    )
}

#[no_mangle]
pub extern "C" fn xm_alloc(len: usize) -> *mut u8 {
    let layout = Layout::from_size_align(len.max(1), 1).expect("valid layout");
    unsafe { alloc(layout) }
}

#[no_mangle]
pub extern "C" fn xm_free(ptr: *mut u8, len: usize) {
    if ptr.is_null() {
        return;
    }
    let layout = Layout::from_size_align(len.max(1), 1).expect("valid layout");
    unsafe { dealloc(ptr, layout) }
}

#[no_mangle]
pub extern "C" fn loom_weave_utf8(ptr: *const u8, len: usize) -> usize {
    let bytes = unsafe { slice::from_raw_parts(ptr, len) };
    let source = std::str::from_utf8(bytes).unwrap_or("");
    let json = weave_source_json(source);
    LAST_RESULT.with(|cell| {
        let mut buf = cell.borrow_mut();
        *buf = json.into_bytes();
        buf.len()
    })
}

#[no_mangle]
pub extern "C" fn xm_result_ptr() -> *const u8 {
    LAST_RESULT.with(|cell| cell.borrow().as_ptr())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weaves_qore_css_security_and_rules_in_single_pass() {
        let src = r#"
import { createSignal } from '@xmcore/qore';
const api = "/api/v1/account/profile";
const trap = "/api/v1/demo/honeypot-trap";
export function Demo() {
  return <div class="flex gap-2 bg-emerald-500"><select><option>a</option></select></div>;
}
"#;
        let json = weave_source_json(src);
        assert!(json.contains("\"stringsProtected\":1"));
        assert!(json.contains("\"honeypotsPreserved\":1"));
        assert!(json.contains("XM_CSS_HARDCODED_PALETTE"));
        assert!(json.contains("LOOM_FORBIDDEN_NATIVE_SELECT"));
        assert!(json.contains("_$template"));
        assert!(json.contains("@xmcore/qore"));
    }
}
