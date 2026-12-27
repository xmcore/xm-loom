//! `xm-loom lib` 库打包与 `xm-loom test-bundle` 单测编织子命令

use anyhow::{bail, Result};
use std::env;
use std::fs;
use std::path::PathBuf;
use xm_loom_core::{build_lib_sync, compile_test_file_sync, LibAliasRule, LibBuildConfig};

pub fn cmd_lib(args: &[String], flag_value: fn(&[String], &str) -> Option<String>) -> Result<()> {
    let as_json = args.iter().any(|a| a == "--json");
    let cfg: LibBuildConfig = if let Some(cfg_path) = flag_value(args, "--config") {
        let raw = fs::read_to_string(&cfg_path)?;
        serde_json::from_str(&raw)?
    } else {
        let entry = flag_value(args, "--entry")
            .or_else(|| args.iter().find(|a| !a.starts_with('-')).cloned())
            .ok_or_else(|| anyhow::anyhow!("用法: xm-loom lib --entry <file> --out <dir> [--file-name <name.js>] [--format es|cjs|umd]"))?;
        let out_dir = flag_value(args, "--out").unwrap_or_else(|| "dist".into());
        let file_name = flag_value(args, "--file-name").unwrap_or_else(|| "index.js".into());
        let format = flag_value(args, "--format").unwrap_or_else(|| "es".into());
        let global_name = flag_value(args, "--name");
        let css_out = flag_value(args, "--css-out");
        let minify = flag_value(args, "--minify").unwrap_or_else(|| "whitespace".into());
        let sourcemap = args.iter().any(|a| a == "--sourcemap");
        let keep_outdir = args.iter().any(|a| a == "--keep-outdir");
        let drop_console = args.iter().any(|a| a == "--drop-console");
        let externals = flag_value(args, "--external")
            .map(|s| s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect())
            .unwrap_or_default();
        let aliases = parse_aliases(args);
        LibBuildConfig {
            entry: PathBuf::from(entry),
            out_dir: PathBuf::from(out_dir),
            file_name,
            format,
            global_name,
            css_out,
            minify,
            sourcemap,
            keep_outdir,
            drop_console,
            aliases,
            externals,
        }
    };

    let rep = build_lib_sync(&cfg)?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&rep)?);
    } else {
        println!(
            "[xm-loom lib] 打包成功: {} ({:.1} KB{}) | 耗时 {} ms",
            rep.out_file,
            rep.js_bytes as f64 / 1024.0,
            if rep.css_bytes > 0 {
                format!(", CSS {:.1} KB", rep.css_bytes as f64 / 1024.0)
            } else {
                String::new()
            },
            rep.elapsed_ms,
        );
    }
    Ok(())
}

pub fn cmd_test_bundle(
    args: &[String],
    flag_value: fn(&[String], &str) -> Option<String>,
) -> Result<()> {
    let root = flag_value(args, "--root")
        .map(PathBuf::from)
        .unwrap_or_else(|| env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let out_dir = flag_value(args, "--out")
        .map(PathBuf::from)
        .unwrap_or_else(|| env::temp_dir().join("xm-loom-test-cache"));
    let runtime_url = flag_value(args, "--runtime")
        .ok_or_else(|| anyhow::anyhow!("缺少必需参数 --runtime <file:///.../test-runtime.mjs>"))?;

    let files: Vec<PathBuf> = collect_positional_files(args);
    if files.is_empty() {
        bail!("用法: xm-loom test-bundle <test-file...> --runtime <url> [--out <dir>] [--root <repo>]");
    }

    let mut outputs = Vec::with_capacity(files.len());
    for f in &files {
        let out = compile_test_file_sync(f, &root, &out_dir, &runtime_url)?;
        outputs.push(out.to_string_lossy().to_string());
    }
    println!("{}", serde_json::to_string(&outputs)?);
    Ok(())
}

fn parse_aliases(args: &[String]) -> Vec<LibAliasRule> {
    let mut rules = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let val = if let Some(v) = args[i].strip_prefix("--alias=") {
            Some(v.to_string())
        } else if args[i] == "--alias" {
            i += 1;
            args.get(i).cloned()
        } else {
            None
        };
        if let Some(pair) = val {
            if let Some((find, replacement)) = pair.split_once('=') {
                rules.push(LibAliasRule {
                    find: find.to_string(),
                    replacement: replacement.to_string(),
                });
            }
        }
        i += 1;
    }
    rules
}

fn collect_positional_files(args: &[String]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if matches!(a.as_str(), "--root" | "--out" | "--runtime") {
            i += 2;
            continue;
        }
        if a.starts_with('-') {
            i += 1;
            continue;
        }
        out.push(PathBuf::from(a));
        i += 1;
    }
    out
}
