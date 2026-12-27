//! AI-Native Overlay VFS 内存事务沙箱与全生态铁律单趟静态裁判

use crate::impact::collect_source_files;
use qore_compiler::analyze_source as analyze_qore;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;
use xm_css_core::compile_source as compile_css_source;

/// 单条虚拟补丁（来自 AI Agent 或 MCP `loom_check_patch`）
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct VirtualPatch {
    pub path: String,
    pub content: String,
}

/// 统一结构化诊断条目（面向 AI 零歧义消费，附带确定性修复建议）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoomDiagnostic {
    pub file: String,
    pub line: usize,
    pub col: usize,
    pub severity: String,
    pub engine: String,
    pub code: String,
    pub message: String,
    pub fix: String,
}

/// 事务干跑汇总报告
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckReport {
    pub ok: bool,
    pub elapsed_ms: u128,
    pub files_checked: usize,
    pub virtual_patches: usize,
    pub error_count: usize,
    pub warning_count: usize,
    pub diagnostics: Vec<LoomDiagnostic>,
}

/// 内存叠加虚拟文件系统（优先读内存补丁，未命中回落真实磁盘）
#[derive(Debug, Default)]
pub struct OverlayVfs {
    overlays: BTreeMap<PathBuf, String>,
}

impl OverlayVfs {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, path: PathBuf, content: String) {
        self.overlays.insert(normalize_path(&path), content);
    }

    pub fn read_to_string(&self, path: &Path) -> std::io::Result<String> {
        let key = normalize_path(path);
        if let Some(mem) = self.overlays.get(&key) {
            return Ok(mem.clone());
        }
        fs::read_to_string(path)
    }

    pub fn overlay_paths(&self) -> Vec<PathBuf> {
        self.overlays.keys().cloned().collect()
    }
}

/// 执行内存事务干跑：可针对目录全扫，也可叠加虚拟补丁仅校验受影响文件
pub fn run_overlay_check(
    target_root: &Path,
    patches: &[VirtualPatch],
    check_patches_only: bool,
) -> CheckReport {
    let started = Instant::now();
    let mut vfs = OverlayVfs::new();
    for p in patches {
        let abs = if Path::new(&p.path).is_absolute() {
            PathBuf::from(&p.path)
        } else {
            target_root.join(&p.path)
        };
        vfs.insert(abs, p.content.clone());
    }

    let files: Vec<PathBuf> = if check_patches_only && !patches.is_empty() {
        vfs.overlay_paths()
    } else {
        let mut set: BTreeSet<PathBuf> = collect_source_files(target_root).into_iter().collect();
        for p in vfs.overlay_paths() {
            set.insert(p);
        }
        set.into_iter().collect()
    };

    let diagnostics: Vec<LoomDiagnostic> = files
        .par_iter()
        .flat_map(|path| {
            let Ok(content) = vfs.read_to_string(path) else { return Vec::new() };
            let rel = path
                .strip_prefix(target_root)
                .unwrap_or(path)
                .to_string_lossy()
                .replace('\\', "/");
            inspect_single_source(&rel, &content)
        })
        .collect();

    let error_count = diagnostics.iter().filter(|d| d.severity == "error").count();
    let warning_count = diagnostics.len() - error_count;

    CheckReport {
        ok: error_count == 0,
        elapsed_ms: started.elapsed().as_millis(),
        files_checked: files.len(),
        virtual_patches: patches.len(),
        error_count,
        warning_count,
        diagnostics,
    }
}

/// 单文件全维度单趟诊断：Qore 编译器规则 + `@xm/css` 样式规则 + 生态铁律
pub fn inspect_single_source(rel_path: &str, content: &str) -> Vec<LoomDiagnostic> {
    let mut out = Vec::new();
    let is_jsx = rel_path.ends_with(".tsx") || rel_path.ends_with(".jsx");
    let is_code = is_jsx || rel_path.ends_with(".ts") || rel_path.ends_with(".js");

    if is_jsx {
        for d in analyze_qore(content) {
            out.push(LoomDiagnostic {
                file: rel_path.to_string(),
                line: d.line,
                col: 1,
                severity: d.severity.to_string(),
                engine: "qore".into(),
                code: d.code.to_string(),
                message: d.message,
                fix: d.repair_hint.to_string(),
            });
        }
    }
    if is_jsx || rel_path.ends_with(".html") {
        let css_res = compile_css_source(content);
        for d in css_res.diagnostics {
            out.push(LoomDiagnostic {
                file: rel_path.to_string(),
                line: d.line,
                col: d.col,
                severity: d.severity.as_str().to_string(),
                engine: "xm-css".into(),
                code: d.code.to_string(),
                message: d.message,
                fix: d.fix_suggestion,
            });
        }
    }
    if is_code {
        check_ecosystem_iron_rules(rel_path, content, is_jsx, &mut out);
    }
    out
}

fn check_ecosystem_iron_rules(
    rel_path: &str,
    content: &str,
    is_jsx: bool,
    out: &mut Vec<LoomDiagnostic>,
) {
    let line_count = content.lines().count();
    if line_count > 300 {
        out.push(LoomDiagnostic {
            file: rel_path.to_string(),
            line: 301,
            col: 1,
            severity: "warning".into(),
            engine: "loom-rule".into(),
            code: "LOOM_FILE_OVER_300_LINES".into(),
            message: format!("文件共 {line_count} 行，超出全生态单文件 300 行红线"),
            fix: "按 page-modular 规范拆分为入口 + Hook + 子组件/子模块".into(),
        });
    }

    let in_ui_pkg = rel_path.contains("packages/frontend/ui/");
    for (idx, line) in content.lines().enumerate() {
        let ln = idx + 1;
        let trimmed = line.trim();
        if trimmed.starts_with("//") || trimmed.starts_with('*') {
            continue;
        }
        if is_jsx && !in_ui_pkg {
            if line.contains("<select") && !line.contains("<Select") {
                out.push(LoomDiagnostic {
                    file: rel_path.to_string(),
                    line: ln,
                    col: 1,
                    severity: "error".into(),
                    engine: "loom-rule".into(),
                    code: "LOOM_FORBIDDEN_NATIVE_SELECT".into(),
                    message: "业务视图禁止手写原生 <select> 标签".into(),
                    fix: "替换为 @xm/ui 的 <Select value={...} onChange={...} options={...} />".into(),
                });
            }
            if line.contains("<input") && line.contains("checkbox") {
                out.push(LoomDiagnostic {
                    file: rel_path.to_string(),
                    line: ln,
                    col: 1,
                    severity: "error".into(),
                    engine: "loom-rule".into(),
                    code: "LOOM_FORBIDDEN_NATIVE_CHECKBOX".into(),
                    message: "业务视图禁止手写原生 checkbox".into(),
                    fix: "替换为 @xm/ui 的 <Checkbox checked={...} onChange={...} />".into(),
                });
            }
        }
        if let Some(ch) = find_forbidden_emoji(line) {
            out.push(LoomDiagnostic {
                file: rel_path.to_string(),
                line: ln,
                col: 1,
                severity: "warning".into(),
                engine: "loom-rule".into(),
                code: "LOOM_FORBIDDEN_EMOJI".into(),
                message: format!("检测到禁止使用的 Emoji 字符 '{ch}'"),
                fix: "替换为 @xm/css 图标类名（如 i-carbon-* / i-ri-*）".into(),
            });
        }
    }
}

fn find_forbidden_emoji(s: &str) -> Option<char> {
    s.chars().find(|&c| {
        let u = c as u32;
        (0x1F300..=0x1FAFF).contains(&u) || (0x2600..=0x26FF).contains(&u)
    })
}

fn normalize_path(p: &Path) -> PathBuf {
    PathBuf::from(p.to_string_lossy().replace('\\', "/").to_lowercase())
}
