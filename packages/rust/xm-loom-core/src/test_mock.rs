//! 天梭测试编织器 `vi.mock()` 编译期规划与 ESM Live Binding 代理生成

use crate::aliases::AliasTable;
use crate::test_mock_scan::{
    collect_factory_keys, collect_imported_names, collect_module_exports, find_vi_mock_calls,
    is_valid_js_ident,
};
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

pub const MOCK_PROXY_PREFIX: &str = "\0loom-mock:";
pub const MOCK_ORIG_PREFIX: &str = "\0loom-mock-orig:";

#[derive(Debug, Clone)]
pub struct MockSpecEntry {
    pub idx: usize,
    pub key: String,
    pub raw_spec: String,
    pub real_path: Option<PathBuf>,
    pub exports: BTreeSet<String>,
}

#[derive(Debug, Default)]
pub struct TestMockPlan {
    pub entries: Vec<MockSpecEntry>,
    pub by_key: HashMap<String, usize>,
    pub rewritten_entry_source: Option<String>,
}

impl TestMockPlan {
    pub fn find_by_key(&self, key: &str) -> Option<&MockSpecEntry> {
        self.by_key.get(key).and_then(|&i| self.entries.get(i))
    }

    pub fn entry(&self, idx: usize) -> Option<&MockSpecEntry> {
        self.entries.get(idx)
    }
}

pub fn normalize_mock_key(p: &Path) -> String {
    let resolved = fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let s = resolved.to_string_lossy().replace('\\', "/");
    let stripped = s.strip_prefix("//?/").unwrap_or(&s);
    stripped.to_ascii_lowercase()
}

/// 扫描入口测试文件中的所有 `vi.mock(spec, factory)`，生成替换源码与代理表
pub fn analyze_test_mocks(
    abs_test: &Path,
    aliases: &AliasTable,
    project_dir: &Path,
    tauri_mock_path: &Path,
) -> TestMockPlan {
    let Ok(src) = fs::read_to_string(abs_test) else {
        return TestMockPlan::default();
    };
    if !src.contains("vi.mock(") {
        return TestMockPlan::default();
    }
    let calls = find_vi_mock_calls(&src);
    if calls.is_empty() {
        return TestMockPlan::default();
    }

    let importer = abs_test.to_string_lossy().to_string();
    let mut plan = TestMockPlan::default();
    let mut out = String::with_capacity(src.len() + 512);
    let mut last = 0usize;

    for call in calls {
        let (key, real_path) = if call.spec == "@tauri-apps/api" || call.spec.starts_with("@tauri-apps/") {
            (call.spec.clone(), Some(tauri_mock_path.to_path_buf()))
        } else if let Some(resolved) = aliases.resolve_relative(&call.spec, Some(&importer), project_dir) {
            (normalize_mock_key(&resolved), Some(resolved))
        } else {
            (call.spec.clone(), None)
        };

        let idx = if let Some(&existing) = plan.by_key.get(&key) {
            existing
        } else {
            let new_idx = plan.entries.len();
            let mut exports = BTreeSet::new();
            if let Some(ref fsrc) = call.factory_src {
                collect_factory_keys(fsrc, &mut exports);
            }
            if let Some(ref rp) = real_path {
                collect_module_exports(rp, aliases, project_dir, &mut exports, 0);
            }
            collect_imported_names(&src, &call.spec, &mut exports);
            plan.entries.push(MockSpecEntry {
                idx: new_idx,
                key: key.clone(),
                raw_spec: call.spec.clone(),
                real_path: real_path.clone(),
                exports,
            });
            plan.by_key.insert(key.clone(), new_idx);
            new_idx
        };

        if let Some(ref fsrc) = call.factory_src {
            collect_factory_keys(fsrc, &mut plan.entries[idx].exports);
        }

        out.push_str(&src[last..call.start]);
        let key_json = serde_json::to_string(&key).unwrap_or_else(|_| "\"\"".into());
        let factory_expr = call.factory_src.as_deref().unwrap_or("undefined");
        let orig_loader = if plan.entries[idx].real_path.is_some() {
            format!("() => import(\"{MOCK_ORIG_PREFIX}{idx}\")")
        } else {
            "async () => ({})".to_string()
        };
        out.push_str(&format!(
            "await globalThis.__LOOM_REGISTER_MOCK__({key_json}, {factory_expr}, {orig_loader})"
        ));
        last = call.end;
    }

    out.push_str(&src[last..]);
    plan.rewritten_entry_source = Some(out);
    plan
}

/// 生成支持 ESM Live Binding 的虚拟代理模块源码
pub fn generate_mock_proxy_code(entry: &MockSpecEntry) -> String {
    let key_json = serde_json::to_string(&entry.key).unwrap_or_else(|_| "\"\"".into());
    let mut code = String::with_capacity(512 + entry.exports.len() * 120);
    code.push_str("let __loom_default;\nexport { __loom_default as default };\n");
    for name in &entry.exports {
        if name == "default" || !is_valid_js_ident(name) {
            continue;
        }
        let name_json = serde_json::to_string(name).unwrap();
        code.push_str(&format!(
            "export let {name} = (...__a) => {{ const __m = globalThis.__LOOM_MOCK_REG__?.[{key_json}]; if (__m && typeof __m[{name_json}] === 'function') return __m[{name_json}](...__a); return __m?.[{name_json}]; }};\n"
        ));
    }
    code.push_str(
        "const __hydrate = (__mod) => {\n  if (!__mod) return;\n  if ('default' in __mod) __loom_default = __mod.default;\n",
    );
    for name in &entry.exports {
        if name == "default" || !is_valid_js_ident(name) {
            continue;
        }
        let name_json = serde_json::to_string(name).unwrap();
        code.push_str(&format!("  if ({name_json} in __mod) {name} = __mod[{name_json}];\n"));
    }
    code.push_str(&format!(
        "}};\n(globalThis.__LOOM_MOCK_HYDRATE__ = globalThis.__LOOM_MOCK_HYDRATE__ || {{}})[{key_json}] = __hydrate;\n"
    ));
    code.push_str(&format!(
        "if (globalThis.__LOOM_MOCK_REG__?.[{key_json}]) __hydrate(globalThis.__LOOM_MOCK_REG__[{key_json}]);\n"
    ));
    code
}
