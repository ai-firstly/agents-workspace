use crate::app::Server;
use axum::{
    body::Body,
    extract::{
        FromRequestParts, Request,
        ws::{CloseFrame as AxumCloseFrame, Message, WebSocket, WebSocketUpgrade},
    },
    http::{HeaderMap, StatusCode},
    response::{Html, IntoResponse, Response},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use futures_util::{SinkExt, StreamExt};
use laravel::{container::Inject, context::Context};
use serde::Deserialize;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixStream,
    sync::OwnedSemaphorePermit,
    time::{Duration, Instant, timeout},
};
use tokio_tungstenite::{
    connect_async,
    tungstenite::{Message as Frame, protocol::CloseFrame as TungsteniteCloseFrame},
};

const LOCAL: &str = "http://127.0.0.1:6768";
const SOCKET: &str = "/run/pair/cli";
const BAD: StatusCode = StatusCode::BAD_GATEWAY;
const MAX_HELLO_BYTES: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairOffer {
    pub pairing_url: String,
    pub endpoint: String,
    pub device_id: String,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct RuntimeDevice {
    #[serde(rename = "deviceId")]
    pub device_id: String,
    pub name: String,
    pub scope: String,
    #[serde(rename = "pairedAt")]
    pub paired_at: u64,
    #[serde(rename = "lastSeenAt")]
    pub last_seen_at: Option<u64>,
}

pub fn valid_device_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

pub fn validate_pairing_offer(raw: &str, base: &str) -> Option<(String, Option<String>)> {
    let encoded = raw.strip_prefix("orca://pair?code=")?;
    let payload: serde_json::Value =
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(encoded).ok()?).ok()?;
    let expected_endpoint = base.replacen("http", "ws", 1);
    if payload["v"] != 2
        || payload["endpoint"] != expected_endpoint
        || payload["scope"] != "runtime"
        || payload["deviceToken"].as_str()?.is_empty()
        || payload["publicKeyB64"].as_str()?.is_empty()
    {
        return None;
    }
    let paired_device_id = payload["pairedDeviceId"].as_str().map(ToOwned::to_owned);
    Some((expected_endpoint, paired_device_id))
}

pub fn is_valid_e2ee_hello(text: &str) -> bool {
    if text.len() > MAX_HELLO_BYTES {
        return false;
    }
    let Ok(val) = serde_json::from_str::<serde_json::Value>(text) else {
        return false;
    };
    let Some(obj) = val.as_object() else {
        return false;
    };
    if obj.get("type").and_then(|v| v.as_str()) != Some("e2ee_hello") {
        return false;
    }
    if obj.get("v").and_then(|v| v.as_u64()) == Some(2) {
        let pk_ok = obj
            .get("clientPublicKeyB64")
            .and_then(|v| v.as_str())
            .is_some_and(|s| !s.is_empty() && s.len() <= 128);
        let nonce_ok = obj
            .get("clientNonceB64")
            .and_then(|v| v.as_str())
            .is_some_and(|s| !s.is_empty() && s.len() <= 128);
        pk_ok && nonce_ok
    } else {
        obj.get("publicKeyB64")
            .and_then(|v| v.as_str())
            .is_some_and(|s| !s.is_empty() && s.len() <= 128)
    }
}

pub async fn ready(s: &Server) -> bool {
    if !std::path::Path::new(SOCKET).exists() {
        return false;
    }
    s.client
        .head(format!("{LOCAL}/web-index.html"))
        .timeout(Duration::from_secs(3))
        .send()
        .await
        .is_ok_and(|r| r.status() == StatusCode::OK)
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

#[derive(Deserialize)]
struct PairIpcResponse {
    #[serde(rename = "pairingUrl")]
    pairing_url: String,
    endpoint: String,
    #[serde(rename = "deviceId")]
    device_id: String,
}

#[derive(Deserialize)]
struct DevicesIpcResponse {
    devices: Vec<RuntimeDevice>,
}

#[derive(Deserialize)]
struct RevokeIpcResponse {
    status: String,
}

pub async fn pair(server: &Server, base: &str) -> Result<PairOffer, StatusCode> {
    let _guard = server
        .pairing
        .try_lock()
        .map_err(|_| StatusCode::CONFLICT)?;
    let raw = ipc_call(
        serde_json::json!({"action": "pair", "address": base}),
        16384,
    )
    .await
    .ok_or(BAD)?;
    let parsed: PairIpcResponse = serde_json::from_str(&raw).map_err(|_| BAD)?;
    let (expected_endpoint, payload_device_id) =
        validate_pairing_offer(&parsed.pairing_url, base).ok_or(BAD)?;
    if parsed.endpoint != expected_endpoint
        || !valid_device_id(&parsed.device_id)
        || payload_device_id
            .as_deref()
            .is_some_and(|id| id != parsed.device_id)
    {
        return Err(BAD);
    }
    Ok(PairOffer {
        pairing_url: parsed.pairing_url,
        endpoint: parsed.endpoint,
        device_id: parsed.device_id,
    })
}

pub async fn devices(server: &Server) -> Result<Vec<RuntimeDevice>, StatusCode> {
    let _guard = server.pairing.lock().await;
    let raw = ipc_call(serde_json::json!({"action": "devices"}), 262_144)
        .await
        .ok_or(BAD)?;
    let parsed: DevicesIpcResponse = serde_json::from_str(&raw).map_err(|_| BAD)?;
    Ok(parsed
        .devices
        .into_iter()
        .filter(|d| valid_device_id(&d.device_id))
        .collect())
}

pub async fn revoke_device(server: &Server, device_id: &str) -> Result<bool, StatusCode> {
    if !valid_device_id(device_id) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let _guard = server.pairing.lock().await;
    let raw = ipc_call(
        serde_json::json!({"action": "revoke", "deviceId": device_id}),
        4096,
    )
    .await
    .ok_or(BAD)?;
    let parsed: RevokeIpcResponse = serde_json::from_str(&raw).map_err(|_| BAD)?;
    Ok(parsed.status == "revoked")
}

#[derive(Clone)]
pub struct ScriptNonce(pub String);

pub async fn web(s: &Server, nonce: &str) -> Result<Response, StatusCode> {
    let html = s
        .client
        .get(format!("{LOCAL}/web-index.html"))
        .send()
        .await
        .map_err(|_| BAD)?
        .error_for_status()
        .map_err(|_| BAD)?
        .text()
        .await
        .map_err(|_| BAD)?;
    let same_origin_t3 = s.domains.same_origin_t3();
    let asset_base = if same_origin_t3 {
        "/orca/assets/"
    } else {
        "./assets/"
    };
    let marker = r#"<script type="module" crossorigin src="./assets/"#;
    let (before, rest) = html.split_once(marker).ok_or(BAD)?;
    let (entry, after) = rest.split_once(r#""></script>"#).ok_or(BAD)?;
    if !entry.starts_with("web-")
        || !entry
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b".-_".contains(&c))
    {
        return Err(BAD);
    }
    let rewrite_assets = |chunk: &str| {
        if same_origin_t3 {
            chunk
                .replace("\"./assets/", "\"/orca/assets/")
                .replace("'./assets/", "'/orca/assets/")
        } else {
            chunk.to_owned()
        }
    };
    let boot = include_str!("../resources/bootstrap.js")
        .replace("@nonce", nonce)
        .replace("@asset_base", asset_base)
        .replace("@entry", entry);
    let script_nonce = crate::auth::random();
    let mut response = Html(format!(
        r#"{}<script nonce="{script_nonce}" type="module">{boot}</script>{}"#,
        rewrite_assets(before),
        rewrite_assets(after),
    ))
    .into_response();
    response.extensions_mut().insert(ScriptNonce(script_nonce));
    Ok(response)
}

pub async fn asset(s: &Server, path: &str, h: &HeaderMap) -> Result<Response, StatusCode> {
    let path = if s.domains.same_origin_t3() {
        path.strip_prefix("/orca").unwrap_or(path)
    } else {
        path
    };
    if !["/assets/", "/cmaps/", "/standard_fonts/", "/wasm/"]
        .iter()
        .any(|prefix| path.starts_with(prefix))
        || path.contains("..")
        || !path
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"/._-".contains(&c))
    {
        return Err(StatusCode::NOT_FOUND);
    }
    let mut request = s.client.get(format!("{LOCAL}{path}"));
    if h.get("accept-encoding")
        .is_some_and(|v| v.to_str().unwrap_or("").contains("gzip"))
    {
        request = request.header("accept-encoding", "gzip");
    }
    let upstream = request.send().await.map_err(|_| BAD)?;
    if upstream.status() != StatusCode::OK {
        return Err(StatusCode::NOT_FOUND);
    }
    let mut response =
        Response::builder().header("cache-control", "private, max-age=86400, immutable");
    for key in ["content-type", "content-encoding", "vary", "content-length"] {
        if let Some(v) = upstream.headers().get(key) {
            response = response.header(key, v);
        }
    }
    response
        .body(Body::from_stream(upstream.bytes_stream()))
        .map_err(|_| BAD)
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

pub async fn upgrade(
    s: Inject<Server>,
    base: String,
    sid: String,
    req: Request,
) -> Result<Response, StatusCode> {
    let mut parts = req.into_parts().0;
    let ws = WebSocketUpgrade::from_request_parts(&mut parts, &())
        .await
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    let context = Context::current().ok_or(StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(ws.on_upgrade(move |browser| context.scope(bridge(browser, s, base, sid))))
}

pub async fn upgrade_native(s: Inject<Server>, req: Request) -> Result<Response, StatusCode> {
    let conn_permit = s
        .native_connections
        .clone()
        .try_acquire_owned()
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let handshake_permit = s
        .native_handshakes
        .clone()
        .try_acquire_owned()
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let mut parts = req.into_parts().0;
    let ws = WebSocketUpgrade::from_request_parts(&mut parts, &())
        .await
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    let context = Context::current().ok_or(StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(ws.on_upgrade(move |client| {
        context.scope(bridge_native(client, conn_permit, Some(handshake_permit)))
    }))
}

async fn bridge(mut browser: WebSocket, s: Inject<Server>, base: String, sid: String) {
    // Orca classifies a direct browser by Origin. Keep its browser permission
    // checks intact, but never pass client cookies or untrusted proxy headers.
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let mut request = "ws://127.0.0.1:6768/?orca-client=web"
        .into_client_request()
        .unwrap();
    request
        .headers_mut()
        .insert("origin", base.parse().unwrap());
    let Ok(Ok((mut upstream, _))) = timeout(Duration::from_secs(5), connect_async(request)).await
    else {
        return;
    };
    let mut tick = tokio::time::interval(Duration::from_secs(10));
    let mut missed = 0;
    // Each leg handles Ping and Pong locally. Keep encrypted text and binary frames intact.
    loop {
        tokio::select! {
            _ = tick.tick() => {
                if !s.auth.lock().unwrap().valid(&base, &sid) || missed >= 4 {
                    break;
                }
                missed += 1;
                if !matches!(timeout(Duration::from_secs(10), browser.send(Message::Ping(Default::default()))).await, Ok(Ok(()))) {
                    break;
                }
            }
            incoming = browser.recv() => {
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
                        if !matches!(timeout(Duration::from_secs(20), browser.send(Message::text(t.to_string()))).await, Ok(Ok(()))) {
                            break;
                        }
                    }
                    Some(Ok(Frame::Binary(b))) => {
                        if !matches!(timeout(Duration::from_secs(20), browser.send(Message::Binary(b))).await, Ok(Ok(()))) {
                            break;
                        }
                    }
                    Some(Ok(Frame::Ping(_) | Frame::Pong(_))) => continue,
                    Some(Ok(Frame::Close(c))) => {
                        let _ = timeout(Duration::from_secs(2), browser.send(to_axum_close(c))).await;
                        break;
                    }
                    _ => break,
                }
            }
        }
    }
}

async fn bridge_native(
    mut client: WebSocket,
    _conn_permit: OwnedSemaphorePermit,
    mut handshake_permit: Option<OwnedSemaphorePermit>,
) {
    // Pre-upstream gate: require a valid Orca E2EE hello before touching the
    // loopback runtime so arbitrary probes cannot consume upstream sockets.
    let hello_text = loop {
        match timeout(Duration::from_secs(5), client.recv()).await {
            Ok(Some(Ok(Message::Text(t)))) if is_valid_e2ee_hello(t.as_str()) => {
                break t.to_string();
            }
            Ok(Some(Ok(Message::Ping(_) | Message::Pong(_)))) => continue,
            _ => {
                let _ = timeout(
                    Duration::from_secs(2),
                    client.send(Message::Close(Some(AxumCloseFrame {
                        code: 4001,
                        reason: "Unauthorized".into(),
                    }))),
                )
                .await;
                return;
            }
        }
    };

    // Native Orca clients authenticate via E2EE deviceToken / device-key proof
    // inside the WebSocket channel. Connect without Origin or cookies so Orca
    // classifies the socket as a native runtime client.
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let request = "ws://127.0.0.1:6768/".into_client_request().unwrap();
    let Ok(Ok((mut upstream, _))) = timeout(Duration::from_secs(5), connect_async(request)).await
    else {
        let _ = timeout(
            Duration::from_secs(2),
            client.send(Message::Close(Some(AxumCloseFrame {
                code: 1011,
                reason: "Upstream unavailable".into(),
            }))),
        )
        .await;
        return;
    };

    if !matches!(
        timeout(
            Duration::from_secs(5),
            upstream.send(Frame::text(hello_text))
        )
        .await,
        Ok(Ok(()))
    ) {
        return;
    }

    let mut client_msgs: u64 = 1;
    let mut upstream_msgs: u64 = 0;
    let auth_deadline = Instant::now() + Duration::from_secs(15);
    let mut tick = tokio::time::interval(Duration::from_secs(30));
    let mut missed = 0;

    loop {
        if handshake_permit.is_some() && client_msgs >= 2 && upstream_msgs >= 2 {
            handshake_permit.take();
        }
        if handshake_permit.is_some() && Instant::now() >= auth_deadline {
            let _ = timeout(
                Duration::from_secs(2),
                client.send(Message::Close(Some(AxumCloseFrame {
                    code: 4001,
                    reason: "Authentication timeout".into(),
                }))),
            )
            .await;
            break;
        }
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
                        client_msgs = client_msgs.saturating_add(1);
                        if !matches!(timeout(Duration::from_secs(20), upstream.send(Frame::text(t.to_string()))).await, Ok(Ok(()))) {
                            break;
                        }
                    }
                    Some(Ok(Message::Binary(b))) => {
                        client_msgs = client_msgs.saturating_add(1);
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
                        upstream_msgs = upstream_msgs.saturating_add(1);
                        if !matches!(timeout(Duration::from_secs(20), client.send(Message::text(t.to_string()))).await, Ok(Ok(()))) {
                            break;
                        }
                    }
                    Some(Ok(Frame::Binary(b))) => {
                        upstream_msgs = upstream_msgs.saturating_add(1);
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
    fn validates_e2ee_hello_frames() {
        assert!(is_valid_e2ee_hello(
            r#"{"type":"e2ee_hello","v":2,"clientPublicKeyB64":"abc","clientNonceB64":"def"}"#
        ));
        assert!(is_valid_e2ee_hello(
            r#"{"type":"e2ee_hello","publicKeyB64":"abc"}"#
        ));
        for bad in [
            "",
            "not json",
            "[]",
            r#"{"type":"status.get"}"#,
            r#"{"type":"e2ee_hello","v":2}"#,
            r#"{"type":"e2ee_hello","v":2,"clientPublicKeyB64":"","clientNonceB64":"def"}"#,
            r#"{"type":"e2ee_hello"}"#,
            &"x".repeat(MAX_HELLO_BYTES + 1),
        ] {
            assert!(!is_valid_e2ee_hello(bad), "{bad}");
        }
    }

    #[test]
    fn validates_pairing_offer_payload() {
        let make = |v: serde_json::Value| {
            format!(
                "orca://pair?code={}",
                URL_SAFE_NO_PAD.encode(v.to_string().as_bytes())
            )
        };
        let good = make(serde_json::json!({
            "v": 2,
            "endpoint": "wss://orca.lagent.run",
            "deviceToken": "secret-token",
            "publicKeyB64": "pubkey-b64",
            "pairedDeviceId": "dev-123",
            "scope": "runtime"
        }));
        assert_eq!(
            validate_pairing_offer(&good, "https://orca.lagent.run"),
            Some(("wss://orca.lagent.run".into(), Some("dev-123".into())))
        );
        assert!(validate_pairing_offer(&good, "https://orca-server.up.railway.app").is_none());

        let mobile = make(serde_json::json!({
            "v": 2,
            "endpoint": "wss://orca.lagent.run",
            "deviceToken": "secret-token",
            "publicKeyB64": "pubkey-b64",
            "scope": "mobile"
        }));
        assert!(validate_pairing_offer(&mobile, "https://orca.lagent.run").is_none());

        let v1 = make(serde_json::json!({
            "v": 1,
            "endpoint": "wss://orca.lagent.run",
            "deviceToken": "secret-token",
            "publicKeyB64": "pubkey-b64",
            "scope": "runtime"
        }));
        assert!(validate_pairing_offer(&v1, "https://orca.lagent.run").is_none());
    }

    #[test]
    fn validates_device_ids() {
        assert!(valid_device_id("72499b36-10ce-44f2-8ba1-638e02d4b427"));
        assert!(valid_device_id("dev_1.2"));
        for bad in ["", "../etc", "a b", "a/b", "id;rm", &"a".repeat(129)] {
            assert!(!valid_device_id(bad), "{bad}");
        }
    }
}
