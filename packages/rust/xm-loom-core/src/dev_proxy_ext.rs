//! 开发反代扩展能力：`loom.config.json` `extraProxy` 流式代理与本地静态媒资回退

use crate::loom_cfg::ExtraProxyRule;
use axum::body::Body;
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use bytes::Bytes;
use std::fs;
use std::path::{Component, Path, PathBuf};

/// 处理 `/static/runtime-assets/v<N>/*`：安全读取本地 staging 静态资源
pub async fn handle_runtime_assets(
    monorepo_root: &Path,
    _client: &reqwest::Client,
    path: &str,
) -> Response {
    let rest = path.strip_prefix("/static/runtime-assets/").unwrap_or("");
    if let Some((ver, rel)) = rest.split_once('/') {
        for base in [".local-releases/runtime-assets", ".runtime-assets-staging"] {
            let root = monorepo_root.join(base).join(ver);
            if let Some(local) = safe_subpath(&root, rel) {
                if local.is_file() {
                    if let Ok(bytes) = fs::read(&local) {
                        let mime = crate::dev_scan::guess_mime(rel);
                        return Response::builder()
                            .status(StatusCode::OK)
                            .header("content-type", mime)
                            .header("access-control-allow-origin", "*")
                            .header("cache-control", "no-cache")
                            .body(Body::from(bytes))
                            .unwrap();
                    }
                }
            }
        }
    }
    (StatusCode::NOT_FOUND, "runtime-assets not found locally").into_response()
}

/// 计算 `extraProxy` 目标 URL（供 HTTP 与 WebSocket 代理统一复用）
pub fn resolve_extra_proxy_url(
    prefix: &str,
    rule: &ExtraProxyRule,
    path_and_query: &str,
    ws: bool,
) -> String {
    let rewritten = if let Some(strip) = &rule.rewrite_prefix {
        let rep = rule.replace_with.as_deref().unwrap_or("");
        path_and_query
            .strip_prefix(strip.as_str())
            .map(|r| format!("{rep}{r}"))
            .unwrap_or_else(|| path_and_query.to_string())
    } else if let Some(rep) = &rule.replace_with {
        path_and_query
            .strip_prefix(prefix)
            .map(|r| format!("{rep}{r}"))
            .unwrap_or_else(|| path_and_query.to_string())
    } else {
        path_and_query.to_string()
    };
    let mut base = rule.target.trim_end_matches('/').to_string();
    if ws {
        base = base
            .replacen("https://", "wss://", 1)
            .replacen("http://", "ws://", 1);
    }
    let suffix = if rewritten.starts_with('/') || rewritten.is_empty() {
        rewritten
    } else {
        format!("/{rewritten}")
    };
    format!("{base}{suffix}")
}

/// 处理 `loom.config.json` 中声明的自定义 `extraProxy`（支持自定义头、流式透传与优雅降级）
pub async fn handle_extra_proxy(
    client: &reqwest::Client,
    prefix: &str,
    rule: &ExtraProxyRule,
    method: Method,
    path_and_query: &str,
    in_headers: &HeaderMap,
    body: Bytes,
) -> Response {
    let target_url = resolve_extra_proxy_url(prefix, rule, path_and_query, false);
    let mut req = client.request(method, &target_url);
    for (k, v) in in_headers {
        let low = k.as_str().to_ascii_lowercase();
        if matches!(
            low.as_str(),
            "host" | "connection" | "keep-alive" | "transfer-encoding" | "upgrade" | "content-length"
        ) {
            continue;
        }
        if low == "x-cookie" {
            req = req.header("cookie", v.as_bytes());
        } else {
            req = req.header(k.as_str(), v.as_bytes());
        }
    }
    for (k, v) in &rule.headers {
        req = req.header(k.as_str(), v.as_str());
    }
    if !body.is_empty() {
        req = req.body(body);
    }

    match req.send().await {
        Ok(up) => {
            let status = StatusCode::from_u16(up.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
            let mut builder = Response::builder()
                .status(status)
                .header("access-control-allow-origin", "*")
                .header("access-control-allow-headers", "Range, Authorization, Content-Type")
                .header("access-control-expose-headers", "*");
            for (k, v) in up.headers() {
                let low = k.as_str().to_ascii_lowercase();
                if matches!(
                    low.as_str(),
                    "transfer-encoding" | "connection" | "keep-alive" | "access-control-allow-origin"
                ) {
                    continue;
                }
                if let (Ok(hn), Ok(hv)) = (
                    HeaderName::from_bytes(k.as_str().as_bytes()),
                    HeaderValue::from_bytes(v.as_bytes()),
                ) {
                    builder = builder.header(hn, hv);
                }
            }
            builder.body(Body::from_stream(up.bytes_stream())).unwrap()
        }
        Err(_) => {
            let st = StatusCode::from_u16(rule.fallback_status.unwrap_or(502))
                .unwrap_or(StatusCode::BAD_GATEWAY);
            let ct = rule
                .fallback_content_type
                .as_deref()
                .unwrap_or("application/json; charset=utf-8");
            let body_str = rule
                .fallback_body
                .clone()
                .unwrap_or_else(|| r#"{"code":502,"message":"ProxyTargetUnreachable","data":null}"#.into());
            Response::builder()
                .status(st)
                .header("content-type", ct)
                .header("access-control-allow-origin", "*")
                .body(Body::from(body_str))
                .unwrap()
        }
    }
}

fn safe_subpath(root: &Path, rel: &str) -> Option<PathBuf> {
    let mut out = root.to_path_buf();
    for comp in Path::new(rel).components() {
        match comp {
            Component::Normal(p) => out.push(p),
            Component::CurDir => {}
            _ => return None,
        }
    }
    Some(out)
}

pub fn is_local_only_path(url: &str) -> bool {
    url.contains("/health")
}

pub fn local_only_fallback(url: &str) -> Response {
    if url.contains("/health") {
        json_response(StatusCode::OK, r#"{"ready":false,"init_complete":false}"#)
    } else {
        json_response(StatusCode::OK, r#"{"code":20000,"data":null}"#)
    }
}

pub fn json_response(status: StatusCode, body: &'static str) -> Response {
    Response::builder()
        .status(status)
        .header("content-type", "application/json; charset=utf-8")
        .header("cache-control", "no-store")
        .body(Body::from(body))
        .unwrap()
}

pub fn xm_chat_fallback(_path_and_query: &str) -> Option<Response> {
    None
}
