//! 天梭原生 AI MCP Server（基于标准 stdio JSON-RPC 2.0 协议）
//!
//! 直接向 Cursor / Antigravity / Claude Code 等 AI Agent 暴露：
//! 1. `loom_check_patch` — 亚秒级内存 Overlay VFS 事务干跑（零写盘）
//! 2. `loom_query_impact` — 毫秒级跨仓语义影响面切片查询
//! 3. `loom_build_product` — 纯 Rust 生产极速构建与体积/耗时结构化报告

use crate::bundler::build_product_sync;
use crate::config::LoomBuildConfig;
use crate::impact::query_workspace_impact;
use crate::vfs_check::{run_overlay_check, VirtualPatch};
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};
use std::path::PathBuf;

/// 启动标准 stdio MCP 服务循环，直到客户端关闭 stdin
pub fn run_stdio_mcp_server(default_root: PathBuf) -> anyhow::Result<()> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = io::BufWriter::new(stdout.lock());

    for line_res in stdin.lock().lines() {
        let line = line_res?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(req) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        let id = req.get("id").cloned();
        let method = req.get("method").and_then(Value::as_str).unwrap_or("");
        let params = req.get("params").cloned().unwrap_or(Value::Null);

        let resp = match method {
            "initialize" => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": "2024-11-05",
                    "serverInfo": { "name": "xm-loom", "version": env!("CARGO_PKG_VERSION") },
                    "capabilities": { "tools": {} }
                }
            })),
            "notifications/initialized" => None,
            "tools/list" => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": { "tools": tool_schemas() }
            })),
            "tools/call" => {
                let result = dispatch_tool_call(&default_root, &params);
                Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": result
                }))
            }
            _ => id.map(|req_id| {
                json!({
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "error": { "code": -32601, "message": format!("未知 MCP 方法: {method}") }
                })
            }),
        };

        if let Some(payload) = resp {
            writeln!(out, "{}", payload)?;
            out.flush()?;
        }
    }
    Ok(())
}

fn tool_schemas() -> Value {
    json!([
        {
            "name": "loom_check_patch",
            "description": "在 Overlay VFS 内存沙箱中亚秒级干跑校验 AI 虚拟补丁（不写盘，同时跑 Qore + @xm/css + 生态铁律诊断）",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "targetDir": { "type": "string", "description": "相对或绝对目标目录" },
                    "patches": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "path": { "type": "string" },
                                "content": { "type": "string" }
                            },
                            "required": ["path", "content"]
                        }
                    },
                    "patchesOnly": { "type": "boolean", "default": true }
                },
                "required": ["patches"]
            }
        },
        {
            "name": "loom_query_impact",
            "description": "毫秒级查询修改指定 @xm/* 包或组件符号将影响哪些全仓文件与下游产品",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "包名或导出符号，如 @xm/ui 或 StandardResponsiveShell" }
                },
                "required": ["query"]
            }
        },
        {
            "name": "loom_build_product",
            "description": "调用天梭纯 Rust 内核对指定产品执行生产构建并返回耗时、模块数与体积报告",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "productDir": { "type": "string", "description": "产品路径，如 products/xm-css" },
                    "productKey": { "type": "string" },
                    "base": { "type": "string", "default": "/" },
                    "security": { "type": "boolean", "default": true }
                },
                "required": ["productDir"]
            }
        }
    ])
}

fn dispatch_tool_call(default_root: &PathBuf, params: &Value) -> Value {
    let name = params.get("name").and_then(Value::as_str).unwrap_or("");
    let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));

    let payload = match name {
        "loom_check_patch" => {
            let target = args
                .get("targetDir")
                .and_then(Value::as_str)
                .map(|s| resolve_dir(default_root, s))
                .unwrap_or_else(|| default_root.clone());
            let patches: Vec<VirtualPatch> = args
                .get("patches")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            let patches_only = args.get("patchesOnly").and_then(Value::as_bool).unwrap_or(true);
            let report = run_overlay_check(&target, &patches, patches_only);
            serde_json::to_value(report).unwrap_or_else(|_| json!({}))
        }
        "loom_query_impact" => {
            let q = args.get("query").and_then(Value::as_str).unwrap_or("");
            let report = query_workspace_impact(default_root, q);
            serde_json::to_value(report).unwrap_or_else(|_| json!({}))
        }
        "loom_build_product" => {
            let dir_str = args.get("productDir").and_then(Value::as_str).unwrap_or("");
            let prod_dir = resolve_dir(default_root, dir_str);
            let key = args.get("productKey").and_then(Value::as_str).map(String::from);
            let base = args.get("base").and_then(Value::as_str).map(String::from);
            let security = args.get("security").and_then(Value::as_bool).unwrap_or(true);
            match LoomBuildConfig::discover(
                prod_dir,
                Some(default_root.clone()),
                key,
                base,
                security,
                false,
            )
            .and_then(|cfg| build_product_sync(&cfg))
            {
                Ok(rep) => serde_json::to_value(rep).unwrap_or_else(|_| json!({})),
                Err(err) => json!({ "ok": false, "error": err.to_string() }),
            }
        }
        _ => json!({ "ok": false, "error": format!("未知工具: {name}") }),
    };

    json!({
        "content": [{ "type": "text", "text": serde_json::to_string_pretty(&payload).unwrap_or_default() }]
    })
}

fn resolve_dir(root: &PathBuf, raw: &str) -> PathBuf {
    let p = PathBuf::from(raw);
    if p.is_absolute() { p } else { root.join(p) }
}
