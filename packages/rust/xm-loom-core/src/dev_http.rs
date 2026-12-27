//! Axum HTTP/WebSocket HMR 请求处理与 WebView2 304 免疫响应器（从 `dev_server.rs` 解耦）

use crate::dev_html::assemble_dev_html_for;
use crate::dev_scan::guess_mime;
use crate::dev_server::DevProductState;
use axum::body::Body;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{FromRequestParts, Request, State};
use axum::http::{Method, StatusCode};
use axum::response::{IntoResponse, Response};
use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;

pub async fn ws_hmr_handler(
    ws: WebSocketUpgrade,
    State(state): State<Arc<DevProductState>>,
) -> impl IntoResponse {
    ws.on_upgrade(move |socket| handle_hmr_socket(socket, state))
}

async fn handle_hmr_socket(socket: WebSocket, state: Arc<DevProductState>) {
    let (mut sender, mut receiver) = socket.split();
    let mut rx = state.hmr_tx.subscribe();
    let hello = serde_json::json!({
        "type": "connected",
        "productKey": state.cfg.product_key,
        "rev": state.revision.load(Ordering::Relaxed),
    });
    let _ = sender.send(Message::Text(hello.to_string().into())).await;

    let send_task = tokio::spawn(async move {
        while let Ok(msg) = rx.recv().await {
            if sender.send(Message::Text(msg.into())).await.is_err() {
                break;
            }
        }
    });
    while let Some(Ok(msg)) = receiver.next().await {
        if matches!(msg, Message::Close(_)) {
            break;
        }
    }
    send_task.abort();
}

pub async fn info_handler(State(state): State<Arc<DevProductState>>) -> impl IntoResponse {
    let body = serde_json::to_string(&state.summary()).unwrap_or_else(|_| "{}".into());
    no_cache_response(StatusCode::OK, "application/json; charset=utf-8", body.into_bytes())
}

pub async fn style_handler(State(state): State<Arc<DevProductState>>) -> impl IntoResponse {
    let css = state.snapshot.read().await.style_css.clone();
    no_cache_response(StatusCode::OK, "text/css; charset=utf-8", css.to_vec())
}

pub async fn favicon_handler(
    State(state): State<Arc<DevProductState>>,
    uri: axum::http::Uri,
) -> impl IntoResponse {
    let fname = uri.path().trim_start_matches('/');
    if matches!(fname, "favicon.svg" | "favicon.ico" | "logo.svg") {
        let pub_file = state.cfg.product_dir.join("public").join(fname);
        if let Ok(bytes) = fs::read(pub_file) {
            let mime = if fname.ends_with(".ico") {
                "image/x-icon"
            } else {
                "image/svg+xml"
            };
            return no_cache_response(StatusCode::OK, mime, bytes);
        }
    }
    if let Some(svg) = &state.favicon_svg {
        return no_cache_response(StatusCode::OK, "image/svg+xml", svg.to_vec());
    }
    StatusCode::NOT_FOUND.into_response()
}

pub async fn fallback_handler(
    State(state): State<Arc<DevProductState>>,
    req: Request,
) -> Response {
    let (mut parts, req_body) = req.into_parts();
    let method = parts.method.clone();
    let uri = parts.uri.clone();
    let raw_path = uri.path();
    if state.proxy.should_proxy(raw_path) {
        let is_ws = parts
            .headers
            .get("upgrade")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.eq_ignore_ascii_case("websocket"));
        if is_ws {
            if let Ok(ws_upgrade) = WebSocketUpgrade::from_request_parts(&mut parts, &state).await {
                return crate::dev_ws_proxy::proxy_websocket(
                    ws_upgrade,
                    state.proxy.clone(),
                    uri,
                    parts.headers,
                )
                .await;
            }
        }
        let body = axum::body::to_bytes(req_body, 512 * 1024 * 1024)
            .await
            .unwrap_or_else(|_| Bytes::new());
        return state.proxy.handle(method, uri, parts.headers, body).await;
    }
    let headers = parts.headers;

    let rel = raw_path.trim_start_matches('/');
    if !rel.is_empty() && rel != "index.html" {
        // 1. 优先命中内存 App 层产出 & 共享 Vendor Blob 池（零磁盘 I/O）
        {
            let snap = state.snapshot.read().await;
            if let Some((mime, bytes)) = snap.app_files.get(rel) {
                return no_cache_response(StatusCode::OK, mime, bytes.to_vec());
            }
            if let Some((mime, hex)) = snap.vendor.files.get(rel) {
                if let Some(bytes) = state.pool.fetch_blob(hex) {
                    return no_cache_response(StatusCode::OK, mime, bytes.to_vec());
                }
            }
            if let Some(eco) = &snap.eco_snap {
                if let Some((mime, hex)) = eco.files.get(rel) {
                    if let Some(bytes) = state.pool.fetch_blob(hex) {
                        return no_cache_response(StatusCode::OK, mime, bytes.to_vec());
                    }
                }
            }
        }
        if rel.starts_with("__loom/spatial/") {
            if state.spatial_boot.read().await.is_none()
                && crate::spatial_boot::has_spatial_boot_source(&state.cfg)
            {
                let stamp = state.packages_stamp.read().unwrap().clone();
                if let Ok(Some(rec)) =
                    crate::spatial_boot::ensure_dev_spatial_boot_bundle(&state.cfg, &state.pool, &stamp).await
                {
                    *state.spatial_boot.write().await = Some(rec);
                }
            }
            if let Some(sp) = state.spatial_boot.read().await.as_ref() {
                if let Some((mime, hex)) = sp.files.get(rel) {
                    if let Some(bytes) = state.pool.fetch_blob(hex) {
                        return no_cache_response(StatusCode::OK, mime, bytes.to_vec());
                    }
                }
            }
        }
        // 2. 其次查找 `public/` 目录静态资产（防路径穿越）
        if let Some(safe) = safe_join(&state.cfg.product_dir.join("public"), rel) {
            if safe.is_file() {
                if let Ok(bytes) = fs::read(&safe) {
                    let mime = guess_mime(rel);
                    return no_cache_response(StatusCode::OK, &mime, bytes);
                }
            }
        }
    }

    // 3. 根路径或 SPA 前端子路由回落返回 Dev HTML
    let wants_html = rel.is_empty()
        || rel == "index.html"
        || (!rel.contains('.')
            && headers
                .get("accept")
                .and_then(|v| v.to_str().ok())
                .map(|a| a.contains("text/html") || a.contains("*/*"))
                .unwrap_or(true));
    if method == Method::GET && wants_html {
        let query = uri.query().unwrap_or("");
        if crate::eco_snap_boot::is_eco_snap_query(&state.cfg.product_key, query) {
            let has_eco = state.snapshot.read().await.eco_snap.is_some();
            if has_eco {
                let html = crate::eco_snap_boot::assemble_dev_eco_snap_html(&state.cfg, state.port);
                return no_cache_response(StatusCode::OK, "text/html; charset=utf-8", html.into_bytes());
            }
        }
        if crate::spatial_boot::is_spatial_overlay_request(raw_path, query)
            && crate::spatial_boot::has_spatial_boot_source(&state.cfg)
        {
            let mut ready = state.spatial_boot.read().await.is_some();
            if !ready {
                let stamp = state.packages_stamp.read().unwrap().clone();
                if let Ok(Some(rec)) =
                    crate::spatial_boot::ensure_dev_spatial_boot_bundle(&state.cfg, &state.pool, &stamp).await
                {
                    *state.spatial_boot.write().await = Some(rec);
                    ready = true;
                }
            }
            if ready {
                let html = crate::spatial_boot::assemble_dev_spatial_boot_html(&state.cfg, state.port);
                return no_cache_response(StatusCode::OK, "text/html; charset=utf-8", html.into_bytes());
            }
        }
        let rev = state.revision.load(Ordering::Relaxed);
        let is_transparent = crate::spatial_boot::is_transparent_subwindow_request(raw_path, query);
        let html = assemble_dev_html_for(&state.cfg, state.port, rev, is_transparent);
        return no_cache_response(StatusCode::OK, "text/html; charset=utf-8", html.into_bytes());
    }

    no_cache_response(StatusCode::NOT_FOUND, "text/plain; charset=utf-8", b"Not Found".to_vec())
}

fn safe_join(root: &Path, rel: &str) -> Option<PathBuf> {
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

/// WebView2 304 免疫响应构造器（严禁 ETag / Last-Modified，杜绝 `ERR_CACHE_READ_FAILURE` 白屏）
pub fn no_cache_response(status: StatusCode, content_type: &str, body: Vec<u8>) -> Response {
    Response::builder()
        .status(status)
        .header("content-type", content_type)
        .header("cache-control", "no-store, no-cache, must-revalidate")
        .header("pragma", "no-cache")
        .header("expires", "0")
        .header("access-control-allow-origin", "*")
        .body(Body::from(body))
        .unwrap()
}
