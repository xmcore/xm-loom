//! 纯 Rust 开发反向代理引擎（支持本地服务优先转发、`loom.config.json` `extraProxy` 与可选远程网关回退）

use crate::dev_proxy_ext::{
    handle_extra_proxy, handle_runtime_assets, is_local_only_path, json_response,
    local_only_fallback, resolve_extra_proxy_url, xm_chat_fallback,
};
use crate::loom_cfg::{ExtraProxyRule, LoomProductJsonConfig};
use crate::registry::{resolve_backend_proxy_routes, BackendServiceRoute};
use axum::body::Body;
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use bytes::Bytes;
use dashmap::DashMap;
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const PORT_HEALTH_TTL: Duration = Duration::from_secs(2);

#[derive(Clone)]
pub struct DevProxyEngine {
    monorepo_root: PathBuf,
    routes: Arc<Vec<BackendServiceRoute>>,
    extra_routes: Arc<Vec<(String, ExtraProxyRule)>>,
    port_health: Arc<DashMap<u16, (bool, Instant)>>,
    client: reqwest::Client,
    follow_client: reqwest::Client,
    remote_gateway: Option<String>,
}

impl DevProxyEngine {
    pub fn new(monorepo_root: &Path, product_dir: &Path, product_key: &str) -> Self {
        let routes = resolve_backend_proxy_routes(monorepo_root, product_dir, product_key);
        let json_cfg = LoomProductJsonConfig::load(product_dir);
        let mut extra_routes: Vec<(String, ExtraProxyRule)> = json_cfg.extra_proxy.into_iter().collect();
        extra_routes.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(8))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        let follow_client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(8))
            .redirect(reqwest::redirect::Policy::limited(5))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        let remote_gateway = std::env::var("LOOM_REMOTE_GATEWAY")
            .ok()
            .map(|s| s.trim().trim_end_matches('/').to_string())
            .filter(|s| !s.is_empty());
        Self {
            monorepo_root: monorepo_root.to_path_buf(),
            routes: Arc::new(routes),
            extra_routes: Arc::new(extra_routes),
            port_health: Arc::new(DashMap::new()),
            client,
            follow_client,
            remote_gateway,
        }
    }

    pub fn route_count(&self) -> usize {
        self.routes.len() + self.extra_routes.len()
    }

    pub fn should_proxy(&self, path: &str) -> bool {
        path.starts_with("/static/runtime-assets/")
            || self.match_route(path).is_some()
            || self.match_extra(path).is_some()
    }

    /// 为 WebSocket 代理推导上游 `ws://`（本地存活直连）或 `wss://`（自定义远端网关）地址
    pub fn resolve_ws_target(&self, path_and_query: &str) -> Option<(String, bool)> {
        let path = path_and_query.split('?').next().unwrap_or(path_and_query);
        if let Some(route) = self.match_route(path) {
            if self.is_local_port_alive(route.local_port) {
                let stripped = path_and_query.strip_prefix(&route.prefix).unwrap_or(path_and_query);
                let tail = if stripped.is_empty() { "/" } else { stripped };
                return Some((format!("ws://127.0.0.1:{}{tail}", route.local_port), false));
            }
            if let Some(gw) = &self.remote_gateway {
                let ws_base = gw
                    .replacen("https://", "wss://", 1)
                    .replacen("http://", "ws://", 1);
                return Some((format!("{ws_base}{path_and_query}"), true));
            }
            return None;
        }
        if let Some((prefix, rule)) = self.match_extra(path) {
            let url = resolve_extra_proxy_url(prefix, rule, path_and_query, true);
            let is_remote = url.starts_with("wss://");
            return Some((url, is_remote));
        }
        None
    }

    fn match_route(&self, path: &str) -> Option<&BackendServiceRoute> {
        self.routes.iter().find(|r| matches_prefix(path, &r.prefix))
    }

    fn match_extra(&self, path: &str) -> Option<&(String, ExtraProxyRule)> {
        self.extra_routes.iter().find(|(p, _)| matches_prefix(path, p))
    }

    fn is_local_port_alive(&self, port: u16) -> bool {
        if let Some(hit) = self.port_health.get(&port) {
            if hit.1.elapsed() < PORT_HEALTH_TTL {
                return hit.0;
            }
        }
        let addr: SocketAddr = ([127, 0, 0, 1], port).into();
        let alive = TcpStream::connect_timeout(&addr, Duration::from_millis(60)).is_ok();
        self.port_health.insert(port, (alive, Instant::now()));
        alive
    }

    /// 执行一次完整的开发反向代理转发（本地优先 + `extraProxy` + 可选远端回退）
    pub async fn handle(
        &self,
        method: Method,
        uri: Uri,
        headers: HeaderMap,
        body: Bytes,
    ) -> Response {
        let path_and_query = uri
            .path_and_query()
            .map(|pq| pq.as_str())
            .unwrap_or_else(|| uri.path());

        if path_and_query.starts_with("/static/runtime-assets/") {
            return handle_runtime_assets(&self.monorepo_root, &self.client, uri.path()).await;
        }

        let std_match = self.match_route(uri.path());
        let ext_match = self.match_extra(uri.path());
        let prefer_extra = match (std_match, ext_match) {
            (None, Some(_)) => true,
            (Some(s), Some((ep, _))) => ep.len() >= s.prefix.len(),
            _ => false,
        };
        if prefer_extra {
            if let Some((prefix, rule)) = ext_match {
                let c = if rule.follow_redirects == Some(true) {
                    &self.follow_client
                } else {
                    &self.client
                };
                return handle_extra_proxy(c, prefix, rule, method, path_and_query, &headers, body).await;
            }
        }

        let Some(route) = std_match else {
            return (StatusCode::NOT_FOUND, "proxy route not found").into_response();
        };

        if self.is_local_port_alive(route.local_port) {
            let stripped = path_and_query
                .strip_prefix(&route.prefix)
                .unwrap_or(path_and_query);
            let stripped = if stripped.is_empty() { "/" } else { stripped };
            let local_url = format!("http://127.0.0.1:{}{}", route.local_port, stripped);
            if let Ok(resp) = self
                .forward_request(&local_url, method.clone(), &headers, body.clone())
                .await
            {
                return resp;
            }
            self.port_health.insert(route.local_port, (false, Instant::now()));
        }

        if is_local_only_path(path_and_query) {
            return local_only_fallback(path_and_query);
        }

        if let Some(gw) = &self.remote_gateway {
            let remote_url = format!("{gw}{path_and_query}");
            if let Ok(resp) = self.forward_request(&remote_url, method, &headers, body).await {
                return resp;
            }
        }

        if let Some(fb) = xm_chat_fallback(path_and_query) {
            return fb;
        }
        json_response(
            StatusCode::BAD_GATEWAY,
            r#"{"code":502,"message":"Upstream service unavailable","data":null}"#,
        )
    }

    async fn forward_request(
        &self,
        url: &str,
        method: Method,
        in_headers: &HeaderMap,
        body: Bytes,
    ) -> anyhow::Result<Response> {
        let mut req = self.client.request(method, url);
        for (k, v) in in_headers {
            let name = k.as_str().to_ascii_lowercase();
            if matches!(
                name.as_str(),
                "host" | "connection" | "keep-alive" | "transfer-encoding" | "upgrade" | "content-length"
            ) {
                continue;
            }
            req = req.header(k.as_str(), v.as_bytes());
        }
        req = req.header("x-loom-dev-proxy", "1");
        if let Some(origin) = in_headers.get("origin").or_else(|| in_headers.get("referer")) {
            req = req.header("x-loom-dev-origin", origin.as_bytes());
        }
        if !body.is_empty() {
            req = req.body(body);
        }

        let upstream = req.send().await?;
        let status = StatusCode::from_u16(upstream.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
        let mut builder = Response::builder().status(status);
        for (k, v) in upstream.headers() {
            let name = k.as_str().to_ascii_lowercase();
            if matches!(name.as_str(), "transfer-encoding" | "connection" | "keep-alive") {
                continue;
            }
            if let (Ok(hn), Ok(hv)) = (
                HeaderName::from_bytes(k.as_str().as_bytes()),
                HeaderValue::from_bytes(v.as_bytes()),
            ) {
                builder = builder.header(hn, hv);
            }
        }
        Ok(builder.body(Body::from_stream(upstream.bytes_stream()))?)
    }
}

fn matches_prefix(path: &str, prefix: &str) -> bool {
    if prefix.ends_with('/') {
        return path.starts_with(prefix);
    }
    path == prefix || path.starts_with(&format!("{prefix}/")) || path.starts_with(&format!("{prefix}?"))
}
