//! `xm-loom` — 天梭纯 Rust 原生命令行与 AI MCP Server 入口

mod dev_cmd;
mod lib_cmd;

use anyhow::{bail, Result};
use dev_cmd::{cmd_cas, cmd_daemon, cmd_dev};
use lib_cmd::{cmd_lib, cmd_test_bundle};
use std::env;
use std::fs;
use std::io::Read;
use std::path::PathBuf;
use xm_loom_core::{
    build_product_sync, query_workspace_impact, run_overlay_check, run_stdio_mcp_server,
    LoomBuildConfig, VirtualPatch,
};

fn main() {
    if let Err(err) = run() {
        eprintln!("[xm-loom] 执行失败: {err}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() || args[0] == "--help" || args[0] == "-h" {
        print_help();
        return Ok(());
    }

    match args[0].as_str() {
        "build" => cmd_build(&args[1..]),
        "lib" => cmd_lib(&args[1..], flag_value),
        "test-bundle" => cmd_test_bundle(&args[1..], flag_value),
        "dev" => cmd_dev(&args[1..], flag_value),
        "daemon" => cmd_daemon(&args[1..], flag_value),
        "cas" => cmd_cas(&args[1..], flag_value),
        "check" => cmd_check(&args[1..]),
        "impact" => cmd_impact(&args[1..]),
        "mcp" => cmd_mcp(&args[1..]),
        "--version" | "-v" => {
            println!("xm-loom {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        other => bail!("未知子命令: {other}（支持 build | dev | daemon | cas | check | impact | mcp）"),
    }
}

fn cmd_build(args: &[String]) -> Result<()> {
    let product_dir = args
        .iter()
        .find(|a| !a.starts_with('-'))
        .map(PathBuf::from)
        .unwrap_or_else(|| env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

    let root = flag_value(args, "--root").map(PathBuf::from);
    let key = flag_value(args, "--product-key");
    let base = flag_value(args, "--base").or_else(|| env::var("VITE_BASE").ok());
    let out_override = flag_value(args, "--out").map(PathBuf::from);
    let no_obf = args.iter().any(|a| a == "--no-obfuscate")
        || env::var("XM_NO_OBFUSCATE").ok().as_deref() == Some("1");
    let is_tauri = args.iter().any(|a| a == "--tauri")
        || env::var("TAURI_ENV_PLATFORM").is_ok()
        || env::var("TAURI_PLATFORM").is_ok();
    let as_json = args.iter().any(|a| a == "--json");

    let mut cfg = LoomBuildConfig::discover(product_dir, root, key, base, !no_obf, is_tauri)?;
    if let Some(out) = out_override {
        cfg.out_dir = out;
    }

    let report = build_product_sync(&cfg)?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        println!(
            "[xm-loom] 构建成功: {} ({}) | 耗时 {} ms | 模块 {} (Qore {}) | CSS类 {} / 图标 {} | 密态串 {} | 产物 {} 文件 ({:.1} KB, JS {:.1} KB, CSS {:.1} KB)",
            report.product_key,
            if report.security_mode { "安全混淆" } else { "极速模式" },
            report.elapsed_ms,
            report.modules_seen,
            report.qore_transformed,
            report.css_classes_unique,
            report.icons_compiled,
            report.strings_protected,
            report.dist_files,
            report.dist_total_bytes as f64 / 1024.0,
            report.dist_js_bytes as f64 / 1024.0,
            report.dist_css_bytes as f64 / 1024.0,
        );
    }
    Ok(())
}

fn cmd_check(args: &[String]) -> Result<()> {
    let target = args
        .iter()
        .find(|a| !a.starts_with('-'))
        .map(PathBuf::from)
        .unwrap_or_else(|| env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

    let patches_only = args.iter().any(|a| a == "--patches-only");
    let strict = args.iter().any(|a| a == "--strict");
    let as_json = args.iter().any(|a| a == "--json");

    let patches: Vec<VirtualPatch> = match flag_value(args, "--patch-json").as_deref() {
        Some("-") => {
            let mut buf = String::new();
            std::io::stdin().read_to_string(&mut buf)?;
            serde_json::from_str(&buf)?
        }
        Some(path) => {
            let raw = fs::read_to_string(path)?;
            serde_json::from_str(&raw)?
        }
        None => Vec::new(),
    };

    let report = run_overlay_check(&target, &patches, patches_only);
    if as_json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        println!(
            "[xm-loom check] 扫描 {} 文件（虚拟补丁 {}）耗时 {} ms | 错误 {} / 警告 {}",
            report.files_checked,
            report.virtual_patches,
            report.elapsed_ms,
            report.error_count,
            report.warning_count
        );
        for d in report.diagnostics.iter().take(30) {
            println!("  [{}][{}] {}:{}:{} - {} -> {}", d.severity, d.code, d.file, d.line, d.col, d.message, d.fix);
        }
    }
    if report.error_count > 0 || (strict && report.warning_count > 0) {
        std::process::exit(1);
    }
    Ok(())
}

fn cmd_impact(args: &[String]) -> Result<()> {
    let query = args
        .iter()
        .find(|a| !a.starts_with('-'))
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("用法: xm-loom impact <query> [--root <repo>] [--json]"))?;
    let root = flag_value(args, "--root")
        .map(PathBuf::from)
        .unwrap_or_else(|| env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let report = query_workspace_impact(&root, &query);
    if args.iter().any(|a| a == "--json") {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        println!(
            "[xm-loom impact] '{}' 耗时 {} ms | 命中 {} 文件 | 影响 {} 个产品: {}",
            report.query,
            report.elapsed_ms,
            report.matched_files.len(),
            report.affected_products.len(),
            report.affected_products.join(", ")
        );
    }
    Ok(())
}

fn cmd_mcp(args: &[String]) -> Result<()> {
    let root = flag_value(args, "--root")
        .map(PathBuf::from)
        .unwrap_or_else(|| env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    run_stdio_mcp_server(root)
}

fn flag_value(args: &[String], name: &str) -> Option<String> {
    let eq_prefix = format!("{name}=");
    for (idx, a) in args.iter().enumerate() {
        if let Some(v) = a.strip_prefix(&eq_prefix) {
            return Some(v.to_string());
        }
        if a == name {
            return args.get(idx + 1).cloned();
        }
    }
    None
}

fn print_help() {
    println!("天梭（xm-loom）纯 Rust AI 原生前端构建、开发与验证引擎");
    println!("用法:");
    println!("  xm-loom build <product-dir> [--root <repo>] [--product-key <key>] [--base <base>] [--no-obfuscate] [--tauri] [--out <dir>] [--json]");
    println!("  xm-loom lib [--config <json> | --entry <file> --out <dir> --format <es|cjs|umd>] [--json]");
    println!("  xm-loom test-bundle <test-file...> --runtime <url> [--out <dir>] [--root <repo>]");
    println!("  xm-loom dev <product-dir> [--port <P>] [--daemon-port <P>] [--standalone] [--kill-port] [--tauri] [--root <repo>]");
    println!("  xm-loom daemon [start|status|stop] [--port <P>] [--root <repo>] [--json]");
    println!("  xm-loom cas [stats|prune] [--max-mb <MB>] [--stale-days <D>] [--scan-vite] [--root <repo>] [--json]");
    println!("  xm-loom check <target> [--patch-json <file|->] [--patches-only] [--strict] [--json]");
    println!("  xm-loom impact <query> [--root <repo>] [--json]");
    println!("  xm-loom mcp [--root <repo>]");
}
