use crate::{app::Server, proxy::valid_device_id};
use axum::{
    body::Body,
    extract::{
        FromRequestParts, Request,
        ws::{CloseFrame as AxumCloseFrame, Message, WebSocket, WebSocketUpgrade},
    },
    http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header},
    response::{IntoResponse, Response},
};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use std::{
    collections::HashSet,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixStream,
    sync::{OwnedSemaphorePermit, Semaphore},
    time::{Duration, timeout},
};
use tokio_tungstenite::{
    connect_async,
    tungstenite::{
        Error as WsError, Message as Frame, client::IntoClientRequest,
        protocol::CloseFrame as TungsteniteCloseFrame,
    },
};

const LOCAL: &str = "http://127.0.0.1:3773";
const LOCAL_WS: &str = "ws://127.0.0.1:3773";
const SOCKET: &str = "/run/pair/t3";
const BAD: StatusCode = StatusCode::BAD_GATEWAY;
const MAX_UPLOAD_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone)]
pub struct T3ProxyState {
    pub origin: String,
    pub client: reqwest::Client,
    pub connections: Arc<Semaphore>,
    pub upstream_http: String,
    pub upstream_ws: String,
}

impl T3ProxyState {
    pub fn new(origin: String, client: reqwest::Client, connections: Arc<Semaphore>) -> Self {
        Self {
            origin,
            client,
            connections,
            upstream_http: LOCAL.to_owned(),
            upstream_ws: LOCAL_WS.to_owned(),
        }
    }
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct T3PairOffer {
    pub id: String,
    #[serde(rename = "pairUrl")]
    pub pair_url: String,
    #[serde(rename = "appUrl")]
    pub app_url: String,
    #[serde(rename = "expiresAt")]
    pub expires_at: String,
    pub label: Option<String>,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct T3Pairing {
    pub id: String,
    pub label: Option<String>,
    #[serde(rename = "createdAt")]
    pub created_at: String,
    #[serde(rename = "expiresAt")]
    pub expires_at: String,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct T3SessionClient {
    pub label: Option<String>,
    #[serde(rename = "deviceType")]
    pub device_type: Option<String>,
    pub os: Option<String>,
    pub browser: Option<String>,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct T3Session {
    #[serde(rename = "sessionId")]
    pub session_id: String,
    pub method: String,
    pub subject: Option<String>,
    pub client: Option<T3SessionClient>,
    pub connected: Option<bool>,
    #[serde(rename = "issuedAt")]
    pub issued_at: Option<String>,
    #[serde(rename = "expiresAt")]
    pub expires_at: Option<String>,
    #[serde(rename = "lastConnectedAt")]
    pub last_connected_at: Option<String>,
}

#[derive(Deserialize)]
struct PairingsIpcResponse {
    pairings: Vec<T3Pairing>,
}

#[derive(Deserialize)]
struct SessionsIpcResponse {
    sessions: Vec<T3Session>,
}

#[derive(Deserialize)]
struct RevokeIpcResponse {
    status: String,
}

pub fn validate_pair_offer(offer: &T3PairOffer, t3_origin: &str) -> bool {
    if !valid_device_id(&offer.id) {
        return false;
    }
    let prefix = format!("{t3_origin}/pair#token=");
    let Some(token) = offer.pair_url.strip_prefix(&prefix) else {
        return false;
    };
    !token.is_empty()
        && token.len() <= 256
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
        && offer.app_url.starts_with("t3code://pair?pairingUrl=")
}

pub fn ensure_secure_cookie(raw: &str, is_https: bool) -> String {
    if !is_https {
        return raw.to_owned();
    }
    let has_secure = raw
        .split(';')
        .skip(1)
        .any(|attr| attr.trim().eq_ignore_ascii_case("secure"));
    if has_secure {
        raw.to_owned()
    } else {
        format!("{raw}; Secure")
    }
}

pub async fn ready_client(client: &reqwest::Client) -> bool {
    if !std::path::Path::new(SOCKET).exists() {
        return false;
    }
    client
        .get(format!("{LOCAL}/.well-known/t3/environment"))
        .timeout(Duration::from_secs(3))
        .send()
        .await
        .is_ok_and(|r| r.status() == StatusCode::OK)
}

pub async fn ready(s: &Server) -> bool {
    if s.domains.t3_origin.is_none() {
        return false;
    }
    ready_client(&s.t3_client).await
}

async fn ipc_call(payload: serde_json::Value, max_bytes: u64) -> Option<String> {
    let mut line = serde_json::to_string(&payload).ok()?;
    line.push('\n');
    timeout(Duration::from_secs(18), async {
        let mut stream = UnixStream::connect(SOCKET).await.ok()?;
        stream.write_all(line.as_bytes()).await.ok()?;
        let mut raw = String::new();
        stream.take(max_bytes).read_to_string(&mut raw).await.ok()?;
        if raw.is_empty() { None } else { Some(raw) }
    })
    .await
    .ok()?
}

pub async fn pair(server: &Server, t3_origin: &str) -> Result<T3PairOffer, StatusCode> {
    let _guard = server
        .t3_pairing
        .try_lock()
        .map_err(|_| StatusCode::CONFLICT)?;
    let raw = ipc_call(
        serde_json::json!({
            "action": "pair",
            "address": t3_origin,
            "label": "Control panel"
        }),
        16384,
    )
    .await
    .ok_or(BAD)?;
    let parsed: T3PairOffer = serde_json::from_str(&raw).map_err(|_| BAD)?;
    if !validate_pair_offer(&parsed, t3_origin) {
        return Err(BAD);
    }
    Ok(parsed)
}

pub async fn pairings(server: &Server) -> Result<Vec<T3Pairing>, StatusCode> {
    let _guard = server.t3_pairing.lock().await;
    let raw = ipc_call(serde_json::json!({"action": "pairings"}), 262_144)
        .await
        .ok_or(BAD)?;
    let parsed: PairingsIpcResponse = serde_json::from_str(&raw).map_err(|_| BAD)?;
    Ok(parsed
        .pairings
        .into_iter()
        .filter(|p| valid_device_id(&p.id))
        .collect())
}

pub async fn revoke_pairing(server: &Server, id: &str) -> Result<bool, StatusCode> {
    if !valid_device_id(id) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let _guard = server.t3_pairing.lock().await;
    let raw = ipc_call(
        serde_json::json!({"action": "revoke_pairing", "id": id}),
        4096,
    )
    .await
    .ok_or(BAD)?;
    let parsed: RevokeIpcResponse = serde_json::from_str(&raw).map_err(|_| BAD)?;
    Ok(parsed.status == "revoked")
}

pub async fn sessions(server: &Server) -> Result<Vec<T3Session>, StatusCode> {
    let _guard = server.t3_pairing.lock().await;
    let raw = ipc_call(serde_json::json!({"action": "sessions"}), 262_144)
        .await
        .ok_or(BAD)?;
    let parsed: SessionsIpcResponse = serde_json::from_str(&raw).map_err(|_| BAD)?;
    Ok(parsed
        .sessions
        .into_iter()
        .filter(|s| valid_device_id(&s.session_id))
        .collect())
}

pub async fn revoke_session(server: &Server, id: &str) -> Result<bool, StatusCode> {
    if !valid_device_id(id) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let _guard = server.t3_pairing.lock().await;
    let raw = ipc_call(
        serde_json::json!({"action": "revoke_session", "id": id}),
        4096,
    )
    .await
    .ok_or(BAD)?;
    let parsed: RevokeIpcResponse = serde_json::from_str(&raw).map_err(|_| BAD)?;
    Ok(parsed.status == "revoked")
}

fn is_hop_by_hop(name: &str) -> bool {
    matches!(
        name,
        "connection"
            | "keep-alive"
            | "proxy-authenticate"
            | "proxy-authorization"
            | "te"
            | "trailer"
            | "transfer-encoding"
            | "upgrade"
    )
}

fn is_untrusted_proxy_header(name: &str) -> bool {
    matches!(
        name,
        "forwarded"
            | "x-forwarded-for"
            | "x-forwarded-host"
            | "x-forwarded-port"
            | "x-forwarded-proto"
            | "x-http-method-override"
            | "x-original-url"
            | "x-rewrite-url"
            | "x-real-ip"
    )
}

fn connection_listed_headers(headers: &HeaderMap) -> HashSet<String> {
    headers
        .get_all(header::CONNECTION)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

fn strip_gateway_cookies(headers: &HeaderMap) -> Option<HeaderValue> {
    let mut kept = Vec::new();
    for val in headers.get_all(header::COOKIE) {
        let Ok(raw) = val.to_str() else {
            continue;
        };
        for part in raw.split(';') {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                continue;
            }
            let name = trimmed.split_once('=').map(|(k, _)| k.trim()).unwrap_or("");
            if matches!(name, "__Host-orca" | "local-orca") {
                continue;
            }
            kept.push(trimmed.to_owned());
        }
    }
    if kept.is_empty() {
        None
    } else {
        HeaderValue::from_str(&kept.join("; ")).ok()
    }
}

fn origin_parts(origin: &str) -> (&str, &str) {
    origin.split_once("://").unwrap()
}

fn origin_port_string(origin: &str) -> String {
    let (scheme, _) = origin_parts(origin);
    url::Url::parse(origin)
        .ok()
        .and_then(|u| u.port())
        .map(|p| p.to_string())
        .unwrap_or_else(|| if scheme == "https" { "443" } else { "80" }.to_owned())
}

fn apply_security_headers(headers: &mut HeaderMap, is_https: bool) {
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("same-origin"),
    );
    if is_https {
        headers.insert(
            header::STRICT_TRANSPORT_SECURITY,
            HeaderValue::from_static("max-age=31536000"),
        );
    }
}

fn valid_target_path(path_and_query: &str) -> bool {
    path_and_query.starts_with('/')
        && !path_and_query.contains('\\')
        && !path_and_query.bytes().any(|b| b < 0x20 || b == 0x7f)
}

pub async fn handle(state: T3ProxyState, req: Request) -> Response {
    let is_https = state.origin.starts_with("https:");
    let mut response = handle_inner(state, req).await;
    apply_security_headers(response.headers_mut(), is_https);
    response
}

async fn handle_inner(state: T3ProxyState, req: Request) -> Response {
    let pq = req
        .uri()
        .path_and_query()
        .map(|v| v.as_str().to_owned())
        .unwrap_or_else(|| req.uri().path().to_owned());
    let path = req.uri().path();
    if !valid_target_path(&pq) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    if req.method() == Method::GET && path == "/healthz" && req.uri().query().is_none() {
        return if ready_client(&state.client).await {
            StatusCode::OK.into_response()
        } else {
            StatusCode::SERVICE_UNAVAILABLE.into_response()
        };
    }

    let is_browser_session = path == "/api/auth/browser-session";
    let headers = req.headers();
    let mut origins = headers.get_all(header::ORIGIN).iter();
    let first_origin = origins.next();
    if origins.next().is_some() {
        return StatusCode::FORBIDDEN.into_response();
    }
    let has_cookie = headers.contains_key(header::COOKIE);
    if let Some(origin) = first_origin
        && (has_cookie || is_browser_session)
        && origin.as_bytes() != state.origin.as_bytes()
    {
        return StatusCode::FORBIDDEN.into_response();
    }

    if crate::app::is_websocket_upgrade(headers) {
        if req.method() != Method::GET {
            return StatusCode::METHOD_NOT_ALLOWED.into_response();
        }
        return proxy_ws(state, &pq, req).await;
    }

    proxy_http(state, &pq, req).await
}

async fn proxy_http(state: T3ProxyState, pq: &str, req: Request) -> Response {
    let method = req.method().clone();
    if !matches!(
        method,
        Method::GET
            | Method::HEAD
            | Method::POST
            | Method::PUT
            | Method::PATCH
            | Method::DELETE
            | Method::OPTIONS
    ) {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    if let Some(len) = req
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<usize>().ok())
        && len > MAX_UPLOAD_BYTES
    {
        return StatusCode::PAYLOAD_TOO_LARGE.into_response();
    }

    let t3_origin = &state.origin;
    let (scheme, host) = origin_parts(t3_origin);
    let port = origin_port_string(t3_origin);
    let is_https = scheme == "https";
    let target = format!("{}{pq}", state.upstream_http);
    let has_body = !matches!(method, Method::GET | Method::HEAD | Method::OPTIONS);
    let mut builder = state.client.request(method, &target);

    let listed = connection_listed_headers(req.headers());
    for (name, value) in req.headers() {
        let lower = name.as_str();
        if lower == "host"
            || lower == "content-length"
            || lower == "cookie"
            || is_hop_by_hop(lower)
            || is_untrusted_proxy_header(lower)
            || listed.contains(lower)
        {
            continue;
        }
        builder = builder.header(name, value);
    }
    if let Some(cookie) = strip_gateway_cookies(req.headers()) {
        builder = builder.header(header::COOKIE, cookie);
    }
    builder = builder
        .header("host", host)
        .header("x-forwarded-proto", scheme)
        .header("x-forwarded-host", host)
        .header("x-forwarded-port", port);

    let too_large = Arc::new(AtomicBool::new(false));
    if has_body {
        let too_large_flag = too_large.clone();
        let mut total = 0usize;
        let body_stream = req.into_body().into_data_stream().map(move |chunk| {
            let bytes = chunk.map_err(std::io::Error::other)?;
            total = total.saturating_add(bytes.len());
            if total > MAX_UPLOAD_BYTES {
                too_large_flag.store(true, Ordering::Relaxed);
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "payload too large",
                ));
            }
            Ok(bytes)
        });
        builder = builder.body(reqwest::Body::wrap_stream(body_stream));
    }

    let upstream = match builder.send().await {
        Ok(res) => res,
        Err(_) => {
            return if too_large.load(Ordering::Relaxed) {
                StatusCode::PAYLOAD_TOO_LARGE.into_response()
            } else {
                BAD.into_response()
            };
        }
    };

    let status = upstream.status();
    let upstream_headers = upstream.headers().clone();
    let upstream_listed = connection_listed_headers(&upstream_headers);
    let mut response = Response::builder().status(status);
    for (name, value) in &upstream_headers {
        let lower = name.as_str();
        if is_hop_by_hop(lower) || upstream_listed.contains(lower) {
            continue;
        }
        if name == header::SET_COOKIE {
            if let Ok(raw) = value.to_str()
                && let Ok(hardened) = HeaderValue::from_str(&ensure_secure_cookie(raw, is_https))
            {
                response = response.header(HeaderName::from_static("set-cookie"), hardened);
            }
            continue;
        }
        response = response.header(name, value);
    }

    response
        .body(Body::from_stream(upstream.bytes_stream()))
        .unwrap_or_else(|_| BAD.into_response())
}

fn wire_close_code(code: u16) -> bool {
    (1000..5000).contains(&code) && !matches!(code, 1004 | 1005 | 1006 | 1015)
}

fn to_axum_close(frame: Option<TungsteniteCloseFrame>) -> Message {
    let converted = frame.and_then(|cf| {
        let code: u16 = cf.code.into();
        wire_close_code(code).then(|| AxumCloseFrame {
            code,
            reason: cf.reason.to_string().into(),
        })
    });
    Message::Close(converted)
}

fn to_tungstenite_close(frame: Option<AxumCloseFrame>) -> Frame {
    let converted = frame.and_then(|cf| {
        wire_close_code(cf.code).then(|| TungsteniteCloseFrame {
            code: cf.code.into(),
            reason: cf.reason.to_string().into(),
        })
    });
    Frame::Close(converted)
}

async fn proxy_ws(state: T3ProxyState, pq: &str, req: Request) -> Response {
    let Ok(conn_permit) = state.connections.clone().try_acquire_owned() else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let (scheme, host) = origin_parts(&state.origin);
    let port = origin_port_string(&state.origin);
    let (mut parts, _body) = req.into_parts();
    let Ok(mut upstream_req) = format!("{}{pq}", state.upstream_ws).into_client_request() else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    for name in [
        header::ORIGIN,
        header::AUTHORIZATION,
        header::USER_AGENT,
        header::SEC_WEBSOCKET_PROTOCOL,
        HeaderName::from_static("dpop"),
    ] {
        for value in parts.headers.get_all(&name) {
            upstream_req.headers_mut().append(&name, value.clone());
        }
    }
    if let Some(cookie) = strip_gateway_cookies(&parts.headers) {
        upstream_req.headers_mut().insert(header::COOKIE, cookie);
    }
    if let Ok(v) = HeaderValue::from_str(host) {
        upstream_req.headers_mut().insert(header::HOST, v.clone());
        upstream_req.headers_mut().insert("x-forwarded-host", v);
    }
    upstream_req.headers_mut().insert(
        "x-forwarded-proto",
        HeaderValue::from_static(if scheme == "https" { "https" } else { "http" }),
    );
    if let Ok(v) = HeaderValue::from_str(&port) {
        upstream_req.headers_mut().insert("x-forwarded-port", v);
    }

    let (upstream, upstream_resp) =
        match timeout(Duration::from_secs(5), connect_async(upstream_req)).await {
            Ok(Ok(pair)) => pair,
            Ok(Err(WsError::Http(resp))) => return resp.status().into_response(),
            _ => return BAD.into_response(),
        };

    let Ok(mut ws) = WebSocketUpgrade::from_request_parts(&mut parts, &()).await else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    if let Some(proto) = upstream_resp
        .headers()
        .get(header::SEC_WEBSOCKET_PROTOCOL)
        .and_then(|v| v.to_str().ok())
    {
        ws = ws.protocols([proto.to_owned()]);
    }
    ws.on_upgrade(move |client| bridge_ws(client, upstream, conn_permit))
}

async fn bridge_ws(
    mut client: WebSocket,
    mut upstream: tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
    _conn_permit: OwnedSemaphorePermit,
) {
    let mut tick = tokio::time::interval(Duration::from_secs(30));
    tick.tick().await;
    let mut missed = 0;
    loop {
        tokio::select! {
            _ = tick.tick() => {
                if missed >= 4 {
                    break;
                }
                missed += 1;
                if !matches!(timeout(Duration::from_secs(10), client.send(Message::Ping(Default::default()))).await, Ok(Ok(()))) {
                    break;
                }
            }
            incoming = client.recv() => {
                missed = 0;
                match incoming {
                    Some(Ok(Message::Text(t))) => {
                        if !matches!(timeout(Duration::from_secs(20), upstream.send(Frame::text(t.to_string()))).await, Ok(Ok(()))) {
                            break;
                        }
                    }
                    Some(Ok(Message::Binary(b))) => {
                        if !matches!(timeout(Duration::from_secs(20), upstream.send(Frame::Binary(b))).await, Ok(Ok(()))) {
                            break;
                        }
                    }
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
                    Some(Ok(Message::Close(c))) => {
                        let _ = timeout(Duration::from_secs(2), upstream.send(to_tungstenite_close(c))).await;
                        break;
                    }
                    _ => break,
                }
            }
            incoming = upstream.next() => {
                match incoming {
                    Some(Ok(Frame::Text(t))) => {
                        if !matches!(timeout(Duration::from_secs(20), client.send(Message::text(t.to_string()))).await, Ok(Ok(()))) {
                            break;
                        }
                    }
                    Some(Ok(Frame::Binary(b))) => {
                        if !matches!(timeout(Duration::from_secs(20), client.send(Message::Binary(b))).await, Ok(Ok(()))) {
                            break;
                        }
                    }
                    Some(Ok(Frame::Ping(_) | Frame::Pong(_))) => continue,
                    Some(Ok(Frame::Close(c))) => {
                        let _ = timeout(Duration::from_secs(2), client.send(to_axum_close(c))).await;
                        break;
                    }
                    _ => break,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hardens_set_cookie_on_https() {
        assert_eq!(
            ensure_secure_cookie(
                "t3_session_3773_abc=xyz; Path=/; HttpOnly; SameSite=Lax",
                true
            ),
            "t3_session_3773_abc=xyz; Path=/; HttpOnly; SameSite=Lax; Secure"
        );
        assert_eq!(
            ensure_secure_cookie("t3_session_3773_abc=xyz; Path=/; Secure; HttpOnly", true),
            "t3_session_3773_abc=xyz; Path=/; Secure; HttpOnly"
        );
        assert_eq!(
            ensure_secure_cookie("t3_session_3773_abc=xyz; Path=/; HttpOnly", false),
            "t3_session_3773_abc=xyz; Path=/; HttpOnly"
        );
    }

    #[test]
    fn validates_t3_pair_offers() {
        let good = T3PairOffer {
            id: "bc619f8a-35cc-4ab7-90bb-65552bb86d2a".into(),
            pair_url: "https://t3.example.test/pair#token=4WJYN2F3FXY7".into(),
            app_url: "t3code://pair?pairingUrl=https%3A%2F%2Ft3.example.test%2Fpair%23token%3D4WJYN2F3FXY7".into(),
            expires_at: "2026-12-26T07:22:04.082Z".into(),
            label: Some("Control panel".into()),
        };
        assert!(validate_pair_offer(&good, "https://t3.example.test"));
        assert!(!validate_pair_offer(&good, "https://other.example.test"));
        let bad_token = T3PairOffer {
            pair_url: "https://t3.example.test/pair#token=bad token".into(),
            ..good.clone()
        };
        assert!(!validate_pair_offer(&bad_token, "https://t3.example.test"));
        let bad_id = T3PairOffer {
            id: "../evil".into(),
            ..good
        };
        assert!(!validate_pair_offer(&bad_id, "https://t3.example.test"));
    }

    #[test]
    fn rejects_invalid_target_paths() {
        assert!(valid_target_path("/"));
        assert!(valid_target_path("/ws?clientSurface=web&ackWindow=4"));
        assert!(!valid_target_path("http://evil.invalid/"));
        assert!(!valid_target_path("/foo\\bar"));
        assert!(!valid_target_path("/foo\r\nbar"));
    }

    #[test]
    fn strips_gateway_cookies_only() {
        let mut h = HeaderMap::new();
        h.insert(
            header::COOKIE,
            HeaderValue::from_static("__Host-orca=secret; t3_session_3773_abc=val; local-orca=x"),
        );
        assert_eq!(
            strip_gateway_cookies(&h).unwrap().to_str().unwrap(),
            "t3_session_3773_abc=val"
        );
        let mut only_gw = HeaderMap::new();
        only_gw.insert(header::COOKIE, HeaderValue::from_static("__Host-orca=only"));
        assert!(strip_gateway_cookies(&only_gw).is_none());
    }
}
