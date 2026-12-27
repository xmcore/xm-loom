//! 全双工 WebSocket 开发反向代理隧道（本地后端优先直连，支持 `extraProxy` 与可选远端网关）

use crate::dev_proxy::DevProxyEngine;
use axum::extract::ws::{CloseFrame, Message as AxumMsg, WebSocket, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::Message as TungMsg;

/// 代理一次前端 WebSocket 握手与双向帧透传（完整透传 `Sec-WebSocket-Protocol` 等鉴权子协议）
pub async fn proxy_websocket(
    ws: WebSocketUpgrade,
    proxy: DevProxyEngine,
    uri: Uri,
    headers: HeaderMap,
) -> Response {
    let path_and_query = uri
        .path_and_query()
        .map(|pq| pq.as_str())
        .unwrap_or_else(|| uri.path());
    let Some((target_url, _is_remote)) = proxy.resolve_ws_target(path_and_query) else {
        return (StatusCode::NOT_FOUND, "ws proxy route not found").into_response();
    };

    let protocols: Vec<String> = headers
        .get("sec-websocket-protocol")
        .and_then(|v| v.to_str().ok())
        .map(|s| {
            s.split(',')
                .map(|p| p.trim().to_string())
                .filter(|p| !p.is_empty())
                .collect()
        })
        .unwrap_or_default();

    let mut req = match target_url.as_str().into_client_request() {
        Ok(r) => r,
        Err(_) => return (StatusCode::BAD_GATEWAY, "invalid upstream ws url").into_response(),
    };
    for key in ["cookie", "authorization", "user-agent", "sec-websocket-protocol"] {
        if let Some(val) = headers.get(key) {
            if let Ok(hv) = val.to_str() {
                if let (Ok(hn), Ok(parsed)) = (
                    key.parse::<tokio_tungstenite::tungstenite::http::HeaderName>(),
                    hv.parse::<tokio_tungstenite::tungstenite::http::HeaderValue>(),
                ) {
                    req.headers_mut().insert(hn, parsed);
                }
            }
        }
    }

    let Ok((upstream_ws, upstream_resp)) = tokio_tungstenite::connect_async(req).await else {
        return (StatusCode::BAD_GATEWAY, "upstream websocket connect failed").into_response();
    };

    let chosen_proto = upstream_resp
        .headers()
        .get("sec-websocket-protocol")
        .and_then(|v| v.to_str().ok())
        .map(String::from)
        .or_else(|| protocols.into_iter().next());

    let upgrade = match chosen_proto {
        Some(p) => ws.protocols([p]),
        None => ws,
    };
    upgrade.on_upgrade(move |client_ws| bridge_sockets(client_ws, upstream_ws))
}

async fn bridge_sockets(
    client_ws: WebSocket,
    upstream_ws: tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
) {
    let (mut c_tx, mut c_rx) = client_ws.split();
    let (mut u_tx, mut u_rx) = upstream_ws.split();

    let c2u = async {
        while let Some(Ok(msg)) = c_rx.next().await {
            let Some(out) = axum_to_tung(msg) else {
                continue;
            };
            if u_tx.send(out).await.is_err() {
                break;
            }
        }
        let _ = u_tx.close().await;
    };

    let u2c = async {
        while let Some(Ok(msg)) = u_rx.next().await {
            let Some(out) = tung_to_axum(msg) else {
                continue;
            };
            if c_tx.send(out).await.is_err() {
                break;
            }
        }
        let _ = c_tx.close().await;
    };

    tokio::select! {
        _ = c2u => {},
        _ = u2c => {},
    }
}

fn axum_to_tung(msg: AxumMsg) -> Option<TungMsg> {
    match msg {
        AxumMsg::Text(t) => Some(TungMsg::Text(t.as_str().into())),
        AxumMsg::Binary(b) => Some(TungMsg::Binary(b)),
        AxumMsg::Ping(p) => Some(TungMsg::Ping(p)),
        AxumMsg::Pong(p) => Some(TungMsg::Pong(p)),
        AxumMsg::Close(frame) => {
            let cf = frame.map(|f| tokio_tungstenite::tungstenite::protocol::CloseFrame {
                code: CloseCode::from(f.code),
                reason: f.reason.as_str().into(),
            });
            Some(TungMsg::Close(cf))
        }
    }
}

fn tung_to_axum(msg: TungMsg) -> Option<AxumMsg> {
    match msg {
        TungMsg::Text(t) => Some(AxumMsg::Text(t.as_str().into())),
        TungMsg::Binary(b) => Some(AxumMsg::Binary(b)),
        TungMsg::Ping(p) => Some(AxumMsg::Ping(p)),
        TungMsg::Pong(p) => Some(AxumMsg::Pong(p)),
        TungMsg::Close(frame) => {
            let cf = frame.map(|f| CloseFrame {
                code: u16::from(f.code),
                reason: f.reason.as_str().into(),
            });
            Some(AxumMsg::Close(cf))
        }
        TungMsg::Frame(_) => None,
    }
}
