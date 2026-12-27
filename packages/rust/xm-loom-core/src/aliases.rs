//! 工作区模块别名表与 Qore 透明替换路径解析器

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct AliasTable {
    pub exact: BTreeMap<String, PathBuf>,
    pub prefixes: Vec<(String, PathBuf)>,
}

impl AliasTable {
    /// 构建精确别名表与前缀别名表（支持 `@xmcore/qore*`、`solid-js` 兼容映射与工作区自动发现）
    pub fn build(pkg_root: &Path, product_dir: &Path) -> Self {
        let src_dir = product_dir.join("src");
        let mut exact = BTreeMap::new();
        let mut prefixes = Vec::new();

        let exact_pairs = [
            ("solid-js/web", pkg_root.join("qore/src/web.ts")),
            ("solid-js/store", pkg_root.join("qore/src/index.ts")),
            ("solid-js", pkg_root.join("qore/src/index.ts")),
            ("@solidjs/web", pkg_root.join("qore/src/web.ts")),
            ("@solidjs/signals", pkg_root.join("qore-signals/src/index.ts")),
            ("@solidjs/router", pkg_root.join("qore-router/src/index.ts")),
            ("@xmcore/qore-router", pkg_root.join("qore-router/src/index.ts")),
            ("@xmcore/qore-signals", pkg_root.join("qore-signals/src/index.ts")),
            ("@xmcore/qore-dom", pkg_root.join("qore-dom/src/index.ts")),
            ("@xmcore/qore-core", pkg_root.join("qore-core/src/index.ts")),
            ("@xmcore/qore-canvas", pkg_root.join("qore-canvas/src/index.ts")),
            ("@xmcore/qore-mini", pkg_root.join("qore-mini/src/index.ts")),
            ("@xmcore/qore", pkg_root.join("qore/src/index.ts")),
            ("@xm/qore-router", pkg_root.join("qore-router/src/index.ts")),
            ("@xm/qore-signals", pkg_root.join("qore-signals/src/index.ts")),
            ("@xm/qore-dom", pkg_root.join("qore-dom/src/index.ts")),
            ("@xm/qore-core", pkg_root.join("qore-core/src/index.ts")),
            ("@xm/qore-canvas", pkg_root.join("qore-canvas/src/index.ts")),
            ("@xm/qore-mini", pkg_root.join("qore-mini/src/index.ts")),
            ("@xm/qore", pkg_root.join("qore/src/index.ts")),
        ];
        for (k, v) in exact_pairs {
            exact.insert(k.to_string(), v);
        }

        prefixes.push(("~/".into(), src_dir.clone()));
        prefixes.push(("@".into(), src_dir));

        if let Ok(entries) = fs::read_dir(pkg_root) {
            let mut names: Vec<String> = entries
                .flatten()
                .filter(|e| e.path().is_dir())
                .map(|e| e.file_name().to_string_lossy().to_string())
                .collect();
            names.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
            for name in names {
                let s = pkg_root.join(&name).join("src");
                if s.exists() {
                    prefixes.push((format!("@xmcore/{name}"), s.clone()));
                    prefixes.push((format!("@xm/{name}"), s));
                }
            }
        }
        Self { exact, prefixes }
    }

    /// 合并项目 `loom.config.json` 中声明的 `extraAlias`（相对项目目录解析）
    pub fn with_extra_aliases(
        mut self,
        product_dir: &Path,
        extra: &BTreeMap<String, String>,
    ) -> Self {
        for (k, v) in extra {
            let target = {
                let p = PathBuf::from(v);
                if p.is_absolute() { p } else { product_dir.join(p) }
            };
            self.prefixes.insert(0, (k.clone(), target));
        }
        self
    }

    pub fn resolve(&self, spec: &str) -> Option<PathBuf> {
        if let Some(p) = self.exact.get(spec) {
            return resolve_existing_file(p);
        }
        for (prefix, target) in &self.prefixes {
            if prefix.ends_with('/') {
                if let Some(rest) = spec.strip_prefix(prefix.as_str()) {
                    return resolve_existing_file(&target.join(rest));
                }
            } else if spec == prefix {
                return resolve_existing_file(target);
            } else if let Some(rest) = spec.strip_prefix(prefix.as_str()) {
                if let Some(sub) = rest.strip_prefix('/') {
                    return resolve_existing_file(&target.join(sub));
                }
            }
        }
        None
    }

    pub fn resolve_relative(&self, spec: &str, importer: Option<&str>, fallback: &Path) -> Option<PathBuf> {
        if let Some(aliased) = self.resolve(spec) {
            return Some(aliased);
        }
        let base_dir = importer
            .and_then(|i| Path::new(i.split('?').next().unwrap_or(i)).parent())
            .unwrap_or(fallback);
        let p = base_dir.join(spec);
        if p.is_file() { Some(p) } else { resolve_existing_file(&p) }
    }
}

pub fn resolve_existing_file(base: &Path) -> Option<PathBuf> {
    if base.is_file() {
        return Some(base.to_path_buf());
    }
    for ext in ["ts", "tsx", "js", "jsx", "mjs", "json", "css"] {
        let mut os = base.as_os_str().to_os_string();
        os.push(".");
        os.push(ext);
        let cand = PathBuf::from(os);
        if cand.is_file() {
            return Some(cand);
        }
    }
    if base.is_dir() {
        for idx in ["index.ts", "index.tsx", "index.js", "index.jsx", "index.mjs"] {
            let cand = base.join(idx);
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}
