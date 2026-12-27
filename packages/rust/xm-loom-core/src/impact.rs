//! 毫秒级跨仓语义影响面查询（供 CLI 与 AI MCP `loom_query_impact` 复用）

use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImpactReport {
    pub query: String,
    pub elapsed_ms: u128,
    pub matched_files: Vec<String>,
    pub affected_products: Vec<String>,
}

/// 并发扫描全仓共享包与活跃产品源码，秒级定位引用指定包或符号的全部受影响产品
pub fn query_workspace_impact(repo_root: &Path, query: &str) -> ImpactReport {
    let started = Instant::now();
    let scan_roots = [repo_root.join("packages/frontend"), repo_root.join("products")];
    let files: Vec<PathBuf> = scan_roots
        .iter()
        .filter(|p| p.is_dir())
        .flat_map(|p| collect_source_files(p))
        .collect();

    let mut matched_files: Vec<String> = files
        .par_iter()
        .filter_map(|p| {
            let text = fs::read_to_string(p).ok()?;
            if text.contains(query) {
                Some(
                    p.strip_prefix(repo_root)
                        .unwrap_or(p)
                        .to_string_lossy()
                        .replace('\\', "/"),
                )
            } else {
                None
            }
        })
        .collect();
    matched_files.sort();

    let mut products = BTreeSet::new();
    for h in &matched_files {
        if let Some(rest) = h.strip_prefix("products/") {
            if let Some(prod) = rest.split('/').next() {
                products.insert(prod.to_string());
            }
        }
    }

    ImpactReport {
        query: query.to_string(),
        elapsed_ms: started.elapsed().as_millis(),
        matched_files,
        affected_products: products.into_iter().collect(),
    }
}

pub fn collect_source_files(root: &Path) -> Vec<PathBuf> {
    if root.is_file() {
        return vec![root.to_path_buf()];
    }
    let mut out = Vec::new();
    let walker = walkdir::WalkDir::new(root).into_iter().filter_entry(|e| {
        let name = e.file_name().to_string_lossy();
        !(name == "node_modules"
            || name == "dist"
            || name == "dist-mp"
            || name == "target"
            || name == ".git"
            || name == "src-tauri"
            || name == "backend"
            || name == "cloud"
            || name == "android"
            || name == "ios"
            || name == "public"
            || name == "gen"
            || name == "build"
            || name == "_archived"
            || name.contains("源码")
            || name.contains("backup")
            || name.contains("副本"))
    });
    for entry in walker.flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy();
        if (name.ends_with(".tsx")
            || name.ends_with(".jsx")
            || name.ends_with(".ts")
            || name.ends_with(".html"))
            && !name.ends_with(".d.ts")
        {
            out.push(entry.into_path());
        }
    }
    out
}
