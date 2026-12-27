use crate::{
    auth::{self, Auth},
    config::{Domains, host_of},
    routes,
    t3_proxy::{self, T3ProxyState},
};
use axum::{
    extract::{Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
};
use laravel::Application;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::Semaphore;

pub const MAX_NATIVE_CONNECTIONS: usize = 64;
pub const MAX_NATIVE_HANDSHAKES: usize = 16;
pub const MAX_T3_CONNECTIONS: usize = 128;

pub struct Server {
    pub domains: Arc<Domains>,
    pub auth: Mutex<Auth>,
    pub client: reqwest::Client,
    pub t3_client: reqwest::Client,
    pub pairing: tokio::sync::Mutex<()>,
    pub t3_pairing: tokio::sync::Mutex<()>,
    pub native_connections: Arc<Semaphore>,
    pub native_handshakes: Arc<Semaphore>,
}
#[derive(Clone)]
pub struct Origin(pub String);

#[derive(Clone)]
struct DispatchState {
    t3: Option<T3ProxyState>,
    t3_host: Option<String>,
    orca_host: String,
    same_origin_t3: bool,
}

fn route_to_gateway_same_origin(method: &Method, path: &str, is_ws: bool) -> bool {
    if is_ws {
        return path == "/";
    }
    matches!(
        path,
        "/healthz" | "/login" | "/logout" | "/control" | "/join" | "/redeem" | "/portal.js"
    ) || path.starts_with("/control/")
        || path == "/web-index.html"
        || path.starts_with("/orca/")
        || path.starts_with("/cmaps/")
        || path.starts_with("/standard_fonts/")
        || path.starts_with("/wasm/")
        || (method == Method::POST && path == "/pair")
}

pub fn is_websocket_upgrade(headers: &HeaderMap) -> bool {
    headers
        .get("upgrade")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("websocket"))
}

pub async fn configure(port: u16) -> axum::Router {
    let domains = Arc::new(Domains::load(port));
    let pass = std::env::var("ADMIN_PASSWORD").expect("Missing ADMIN_PASSWORD");
    configure_with(domains, &pass).await
}

pub(crate) async fn configure_with(domains: Arc<Domains>, pass: &str) -> axum::Router {
    let server_domains = domains.clone();
    let pass = pass.to_owned();
    let t3_client_slot = Arc::new(std::sync::OnceLock::new());
    let slot_for_services = t3_client_slot.clone();
    // The outer guard restricts exact host:port and the probe path. Laravel
    // separately checks DNS names and otherwise trusts only APP_URL.
    let hosts = vec![
        url::Url::parse(&domains.origin())
            .unwrap()
            .host_str()
            .unwrap()
            .to_owned(),
        "healthcheck.railway.app".into(),
    ];
    let app = Application::configure()
        .with_middleware(move |middleware, _| {
            middleware.trust_hosts(hosts);
        })
        .with_env("APP_KEY", auth::random()[..32].to_owned())
        .with_env("APP_URL", domains.origin())
        .with_env("APP_ENV", "production")
        .with_env("APP_DEBUG", "false")
        .with_services(move |app| {
            let t3_client = reqwest::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(Duration::from_secs(5))
                .read_timeout(Duration::from_secs(120))
                .build()
                .unwrap();
            let _ = slot_for_services.set(t3_client.clone());
            let server = Server {
                domains: server_domains,
                auth: Mutex::new(Auth::new(&pass)),
                client: reqwest::Client::builder()
                    .no_proxy()
                    .redirect(reqwest::redirect::Policy::none())
                    .timeout(Duration::from_secs(40))
                    .build()
                    .unwrap(),
                t3_client,
                pairing: tokio::sync::Mutex::new(()),
                t3_pairing: tokio::sync::Mutex::new(()),
                native_connections: Arc::new(Semaphore::new(MAX_NATIVE_CONNECTIONS)),
                native_handshakes: Arc::new(Semaphore::new(MAX_NATIVE_HANDSHAKES)),
            };
            app.instance(server);
        })
        .with_routing(|routing, _| {
            routing.routes(routes::web::register);
        })
        .create();
    app.boot().await.expect("Laravel boot");
    let t3_client = t3_client_slot
        .get()
        .cloned()
        .expect("t3_client initialized");
    let t3_host = domains.t3_origin.as_deref().map(|o| host_of(o).to_owned());
    let orca_host = host_of(&domains.origin()).to_owned();
    let same_origin_t3 = domains.same_origin_t3();
    let t3 = domains.t3_origin.clone().map(|origin| {
        T3ProxyState::new(
            origin,
            t3_client,
            Arc::new(Semaphore::new(MAX_T3_CONNECTIONS)),
        )
    });
    let dispatch_state = DispatchState {
        t3,
        t3_host,
        orca_host,
        same_origin_t3,
    };
    app.into_router()
        .layer(axum::extract::DefaultBodyLimit::max(8192))
        .layer(middleware::from_fn_with_state(domains, guard))
        .layer(middleware::from_fn_with_state(
            dispatch_state,
            host_dispatch,
        ))
}

async fn host_dispatch(State(state): State<DispatchState>, req: Request, next: Next) -> Response {
    if let (Some(t3_host), Some(t3_state)) = (state.t3_host.as_deref(), state.t3.as_ref()) {
        let headers = req.headers();
        if headers.get_all("host").iter().count() == 1 && req.uri().authority().is_none() {
            let host = headers.get("host").and_then(|h| h.to_str().ok());
            if state.same_origin_t3 {
                if host == Some(state.orca_host.as_str()) {
                    let is_ws = is_websocket_upgrade(headers);
                    if !route_to_gateway_same_origin(req.method(), req.uri().path(), is_ws) {
                        return t3_proxy::handle(t3_state.clone(), req).await;
                    }
                }
            } else if host == Some(t3_host) {
                return t3_proxy::handle(t3_state.clone(), req).await;
            }
        }
    }
    next.run(req).await
}

async fn guard(State(domains): State<Arc<Domains>>, mut req: Request, next: Next) -> Response {
    let path = req.uri().path().to_owned();
    let health = path == "/healthz" && req.method() == Method::GET;
    let headers = req.headers();
    let host = headers
        .get("host")
        .and_then(|h| h.to_str().ok())
        .unwrap_or("");
    if headers.get_all("host").iter().count() != 1 || req.uri().authority().is_some() {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let authorized = host_of(&domains.origin()) == host;
    if !authorized && !(health && host == "healthcheck.railway.app") {
        return StatusCode::MISDIRECTED_REQUEST.into_response();
    }
    let base = if authorized {
        domains.origin()
    } else {
        String::new()
    };
    let is_native_ws = req.method() == Method::GET
        && path == "/"
        && req.uri().query().is_none()
        && is_websocket_upgrade(headers);
    let mut origins = headers.get_all("origin").iter();
    match origins.next() {
        Some(value) if value != base.as_str() || origins.next().is_some() => {
            return StatusCode::FORBIDDEN.into_response();
        }
        None if req.method() == Method::POST
            || (headers.contains_key("upgrade") && !is_native_ws) =>
        {
            return StatusCode::FORBIDDEN.into_response();
        }
        _ => (),
    }
    if req.uri().query().is_some()
        && !path.starts_with("/assets/")
        && !path.starts_with("/orca/assets/")
        && !(path == "/"
            && headers.contains_key("upgrade")
            && req.uri().query() == Some("orca-client=web"))
    {
        return StatusCode::BAD_REQUEST.into_response();
    }
    for h in [
        "forwarded",
        "x-forwarded-for",
        "x-forwarded-host",
        "x-forwarded-port",
        "x-forwarded-proto",
        "x-http-method-override",
        "x-original-url",
        "x-rewrite-url",
    ] {
        req.headers_mut().remove(h);
    }
    req.extensions_mut().insert(Origin(base.clone()));
    let mut response = next.run(req).await;
    let script_nonce = response
        .extensions_mut()
        .remove::<crate::proxy::ScriptNonce>();
    let h = response.headers_mut();
    for (k, v) in [
        ("referrer-policy", "same-origin"),
        ("x-content-type-options", "nosniff"),
        ("x-frame-options", "DENY"),
        ("cross-origin-resource-policy", "same-origin"),
    ] {
        h.insert(k, HeaderValue::from_static(v));
    }
    if !h.contains_key("cache-control") || !path.starts_with("/assets/") {
        h.insert(
            "cache-control",
            HeaderValue::from_static("private, no-store"),
        );
    }
    if base.starts_with("https:") {
        h.insert(
            "strict-transport-security",
            HeaderValue::from_static("max-age=31536000"),
        );
    }
    let csp = if let Some(crate::proxy::ScriptNonce(nonce)) = script_nonce {
        format!(
            "default-src 'self' blob: data:; script-src 'self' 'nonce-{nonce}' 'wasm-unsafe-eval' blob:; style-src 'self' 'unsafe-inline'; connect-src 'self' {} blob: data:; frame-ancestors 'none'; base-uri 'none'; form-action 'self'; object-src 'none'",
            base.replacen("http", "ws", 1)
        )
    } else {
        "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'".into()
    };
    h.insert(
        "content-security-policy",
        HeaderValue::from_str(&csp).unwrap(),
    );
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::{
        connect_async,
        tungstenite::{Message as WsMsg, client::IntoClientRequest},
    };

    async fn spawn_test_gateway() -> String {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let base = format!("http://localhost:{port}");
        let pass = auth::random();
        let domains = Arc::new(Domains::new_with_t3(base.clone(), None));
        let router = configure_with(domains, &pass).await;
        tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        base
    }

    #[tokio::test]
    async fn gateway_security_boundaries_for_http_browser_and_native_ws() {
        let base = spawn_test_gateway().await;
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();

        // Unknown Host -> 421
        let res = client
            .get(format!("{base}/login"))
            .header("host", "evil.invalid")
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::MISDIRECTED_REQUEST);

        // Native credential in Authorization header cannot access admin / management routes
        let res = client
            .get(format!("{base}/control"))
            .header("authorization", "Bearer fake-orca-device-token")
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::SEE_OTHER);
        assert_eq!(res.headers().get("location").unwrap(), "/login");

        for admin_post in [
            "/control/native-pair",
            "/control/revoke-runtime",
            "/control/invite",
        ] {
            let res = client
                .post(format!("{base}{admin_post}"))
                .header("origin", &base)
                .header("authorization", "Bearer fake-orca-device-token")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(format!("csrf=bogus&value={base}"))
                .send()
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::FORBIDDEN, "{admin_post}");
        }

        // Browser WS on /?orca-client=web without cookie -> 401
        let mut req = format!("{}/?orca-client=web", base.replacen("http", "ws", 1))
            .into_client_request()
            .unwrap();
        req.headers_mut().insert("origin", base.parse().unwrap());
        let err = connect_async(req).await.unwrap_err();
        assert!(matches!(
            err,
            tokio_tungstenite::tungstenite::Error::Http(r) if r.status() == StatusCode::UNAUTHORIZED
        ));

        // Browser WS on /?orca-client=web without Origin -> 403
        let req = format!("{}/?orca-client=web", base.replacen("http", "ws", 1))
            .into_client_request()
            .unwrap();
        let err = connect_async(req).await.unwrap_err();
        assert!(matches!(
            err,
            tokio_tungstenite::tungstenite::Error::Http(r) if r.status() == StatusCode::FORBIDDEN
        ));

        // Browser WS trying to use native / path WITH Origin -> 400
        let mut req = format!("{}/", base.replacen("http", "ws", 1))
            .into_client_request()
            .unwrap();
        req.headers_mut().insert("origin", base.parse().unwrap());
        let err = connect_async(req).await.unwrap_err();
        assert!(matches!(
            err,
            tokio_tungstenite::tungstenite::Error::Http(r) if r.status() == StatusCode::BAD_REQUEST
        ));

        // Native WS with unknown Host -> 421
        let mut req = format!("{}/", base.replacen("http", "ws", 1))
            .into_client_request()
            .unwrap();
        req.headers_mut()
            .insert("host", "evil.invalid".parse().unwrap());
        let err = connect_async(req).await.unwrap_err();
        assert!(matches!(
            err,
            tokio_tungstenite::tungstenite::Error::Http(r) if r.status() == StatusCode::MISDIRECTED_REQUEST
        ));

        // Native WS on / without Origin sending bogus non-e2ee_hello -> rejected by pre-upstream gate with 4001
        let req = format!("{}/", base.replacen("http", "ws", 1))
            .into_client_request()
            .unwrap();
        let (mut ws, _) = connect_async(req).await.unwrap();
        ws.send(WsMsg::text(r#"{"method":"status.get"}"#))
            .await
            .unwrap();
        let msg = ws.next().await.unwrap().unwrap();
        match msg {
            WsMsg::Close(Some(cf)) => assert_eq!(u16::from(cf.code), 4001),
            other => panic!("expected close 4001, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn t3_proxy_isolates_host_rewrites_headers_streams_large_body_and_relays_ws() {
        use axum::{
            extract::{FromRequestParts, ws::WebSocketUpgrade},
            routing::any,
        };
        let upstream_listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let upstream_port = upstream_listener.local_addr().unwrap().port();
        let upstream = axum::Router::new().fallback(any(|req: Request| async move {
            if is_websocket_upgrade(req.headers()) {
                let pq = req
                    .uri()
                    .path_and_query()
                    .map(|v| v.as_str())
                    .unwrap_or("")
                    .to_owned();
                let xfp = req
                    .headers()
                    .get("x-forwarded-proto")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_owned();
                let host = req
                    .headers()
                    .get("host")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_owned();
                let mut parts = req.into_parts().0;
                let ws = WebSocketUpgrade::from_request_parts(&mut parts, &())
                    .await
                    .unwrap();
                return ws.on_upgrade(move |mut sock| async move {
                    let _ = sock
                        .send(axum::extract::ws::Message::text(format!(
                            "pq={pq};xfp={xfp};host={host}"
                        )))
                        .await;
                    if let Some(Ok(msg)) = sock.recv().await {
                        let _ = sock.send(msg).await;
                    }
                });
            }
            let path = req.uri().path_and_query().unwrap().as_str().to_owned();
            let host = req
                .headers()
                .get("host")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_owned();
            let xfp = req
                .headers()
                .get("x-forwarded-proto")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_owned();
            let xff = req.headers().get("x-forwarded-for").is_some();
            let body = axum::body::to_bytes(req.into_body(), 1024 * 1024)
                .await
                .unwrap();
            axum::response::Response::builder()
                .header(
                    "set-cookie",
                    "t3_session_3773_abc=val; Path=/; HttpOnly; SameSite=Lax",
                )
                .header("content-type", "application/json")
                .body(axum::body::Body::from(
                    serde_json::json!({
                        "path": path,
                        "host": host,
                        "xfp": xfp,
                        "hasXff": xff,
                        "bodyLen": body.len(),
                    })
                    .to_string(),
                ))
                .unwrap()
        }));
        tokio::spawn(async move {
            axum::serve(upstream_listener, upstream).await.unwrap();
        });

        // Full gateway host_dispatch check: Orca host does not leak T3, T3 host does not expose /control
        let orca_listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let orca_port = orca_listener.local_addr().unwrap().port();
        let orca_base = format!("http://localhost:{orca_port}");
        let t3_base = format!("http://t3.localhost:{orca_port}");
        let domains = Arc::new(Domains::new_with_t3(orca_base.clone(), Some(t3_base)));
        let gw_router = configure_with(domains, &auth::random()).await;
        tokio::spawn(async move {
            axum::serve(orca_listener, gw_router).await.unwrap();
        });

        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        let t3_state = T3ProxyState {
            origin: "https://t3.example.test".into(),
            client: client.clone(),
            connections: Arc::new(Semaphore::new(4)),
            upstream_http: format!("http://127.0.0.1:{upstream_port}"),
            upstream_ws: format!("ws://127.0.0.1:{upstream_port}"),
        };
        let gw_listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let gw_port = gw_listener.local_addr().unwrap().port();
        let router = axum::Router::new().fallback(any(move |req: Request| {
            let st = t3_state.clone();
            async move { t3_proxy::handle(st, req).await }
        }));
        tokio::spawn(async move {
            axum::serve(gw_listener, router).await.unwrap();
        });

        // Forged proxy headers are stripped and replaced with trusted HTTPS origin values,
        // Set-Cookie gains Secure, and payloads larger than Orca's 8 KiB limit succeed.
        let payload = vec![b'a'; 16 * 1024];
        let res = client
            .post(format!("http://127.0.0.1:{gw_port}/api/upload?foo=1&bar=2"))
            .header("x-forwarded-proto", "http")
            .header("x-forwarded-host", "evil.invalid")
            .header("x-forwarded-for", "1.2.3.4")
            .body(payload)
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let sc = res.headers().get("set-cookie").unwrap().to_str().unwrap();
        assert!(sc.contains("; Secure"), "expected Secure cookie, got {sc}");
        assert_eq!(
            res.headers()
                .get("x-content-type-options")
                .unwrap()
                .to_str()
                .unwrap(),
            "nosniff"
        );
        let json: serde_json::Value = serde_json::from_slice(&res.bytes().await.unwrap()).unwrap();
        assert_eq!(json["path"], "/api/upload?foo=1&bar=2");
        assert_eq!(json["host"], "t3.example.test");
        assert_eq!(json["xfp"], "https");
        assert_eq!(json["hasXff"], false);
        assert_eq!(json["bodyLen"], 16 * 1024);

        // Cookie + mismatched Origin -> 403 (CSRF/CSWSH defense)
        let res = client
            .post(format!("http://127.0.0.1:{gw_port}/api/auth/logout"))
            .header("cookie", "t3_session_3773_abc=val")
            .header("origin", "https://evil.invalid")
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::FORBIDDEN);

        // Login CSRF: /api/auth/browser-session with mismatched Origin -> 403 even without Cookie
        let res = client
            .post(format!(
                "http://127.0.0.1:{gw_port}/api/auth/browser-session"
            ))
            .header("origin", "https://evil.invalid")
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::FORBIDDEN);

        // Upload > 64 MiB rejected immediately with 413
        let res = client
            .post(format!("http://127.0.0.1:{gw_port}/api/upload"))
            .header("content-length", (65 * 1024 * 1024).to_string())
            .body("")
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::PAYLOAD_TOO_LARGE);

        // WebSocket upgrade preserves query string and trusted headers and relays echo
        let req = format!("ws://127.0.0.1:{gw_port}/ws?clientSurface=web&ackWindow=4")
            .into_client_request()
            .unwrap();
        let (mut ws, _) = connect_async(req).await.unwrap();
        let first = ws.next().await.unwrap().unwrap().into_text().unwrap();
        assert_eq!(
            first,
            "pq=/ws?clientSurface=web&ackWindow=4;xfp=https;host=t3.example.test"
        );
        ws.send(WsMsg::text("ping-t3")).await.unwrap();
        let echoed = loop {
            match ws.next().await.unwrap().unwrap() {
                WsMsg::Ping(_) | WsMsg::Pong(_) => continue,
                other => break other.into_text().unwrap(),
            }
        };
        assert_eq!(echoed, "ping-t3");

        // Verify cross-host isolation on the live gateway router
        let res = client
            .get(format!("{orca_base}/control/t3/status"))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
        // On T3 host, /control does NOT redirect to Orca /login; it routes to T3 upstream
        // (502 when nothing listens on 127.0.0.1:3773, or 200 T3 SPA if T3 Code is running locally).
        let res = client
            .get(format!("http://127.0.0.1:{orca_port}/control"))
            .header("host", format!("t3.localhost:{orca_port}"))
            .send()
            .await
            .unwrap();
        assert_ne!(res.status(), StatusCode::SEE_OTHER);
        assert!(res.headers().get("location").is_none());
        if res.status() == StatusCode::OK {
            let body = res.text().await.unwrap();
            assert!(!body.contains("Agents Workspace"));
        } else {
            assert_eq!(res.status(), StatusCode::BAD_GATEWAY);
        }
    }

    #[tokio::test]
    async fn single_domain_multiplexes_orca_t3_and_admin_safely() {
        for (method, path, is_ws, expect_gw) in [
            (Method::GET, "/", false, false),
            (Method::GET, "/pair", false, false),
            (Method::POST, "/pair", false, true),
            (Method::GET, "/assets/index.js", false, false),
            (Method::GET, "/orca/assets/web-abc.js", false, true),
            (Method::GET, "/cmaps/foo.bcmap", false, true),
            (Method::GET, "/standard_fonts/f.ttf", false, true),
            (Method::GET, "/wasm/a.wasm", false, true),
            (Method::GET, "/web-index.html", false, true),
            (Method::GET, "/control", false, true),
            (Method::POST, "/control/t3/pair", false, true),
            (Method::GET, "/login", false, true),
            (Method::POST, "/logout", false, true),
            (Method::GET, "/join", false, true),
            (Method::POST, "/redeem", false, true),
            (Method::GET, "/portal.js", false, true),
            (Method::GET, "/healthz", false, true),
            (Method::GET, "/.well-known/t3/environment", false, false),
            (Method::POST, "/oauth/token", false, false),
            (Method::POST, "/oauth/mcp/token", false, false),
            (Method::GET, "/api/auth/session", false, false),
            (Method::GET, "/", true, true),
            (Method::GET, "/ws", true, false),
            (Method::GET, "/ws/voice", true, false),
        ] {
            assert_eq!(
                route_to_gateway_same_origin(&method, path, is_ws),
                expect_gw,
                "{method} {path} ws={is_ws}"
            );
        }

        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let base = format!("http://localhost:{port}");
        let domains = Arc::new(Domains::new_with_t3(base.clone(), Some(base.clone())));
        let router = configure_with(domains, &auth::random()).await;
        tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });

        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();

        // Admin & Orca paths stay on the gateway router
        assert_eq!(
            client
                .get(format!("{base}/control"))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::SEE_OTHER
        );
        assert_eq!(
            client
                .get(format!("{base}/login"))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );
        assert_eq!(
            client
                .get(format!("{base}/web-index.html"))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::SEE_OTHER
        );
        assert_eq!(
            client
                .get(format!("{base}/orca/assets/web-test.js?v=1"))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );

        // Unknown host -> 421 even in single-domain mode
        assert_eq!(
            client
                .get(format!("{base}/"))
                .header("host", "evil.invalid")
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::MISDIRECTED_REQUEST
        );
        assert_eq!(
            client
                .get(format!("{base}/"))
                .header("host", "healthcheck.railway.app")
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::MISDIRECTED_REQUEST
        );

        // GET /, GET /pair, and GET /assets/* bypass the Orca gateway guards and hit T3 upstream
        for path in ["/", "/pair", "/assets/index.js"] {
            let res = client.get(format!("{base}{path}")).send().await.unwrap();
            assert_ne!(res.status(), StatusCode::SEE_OTHER, "{path}");
            assert_ne!(res.status(), StatusCode::UNAUTHORIZED, "{path}");
        }

        // Orca native WS on / still hits the e2ee_hello gate
        let req = format!("{}/", base.replacen("http", "ws", 1))
            .into_client_request()
            .unwrap();
        let (mut ws, _) = connect_async(req).await.unwrap();
        ws.send(WsMsg::text(r#"{"method":"status.get"}"#))
            .await
            .unwrap();
        match ws.next().await.unwrap().unwrap() {
            WsMsg::Close(Some(cf)) => assert_eq!(u16::from(cf.code), 4001),
            other => panic!("expected close 4001, got {other:?}"),
        }

        // Orca browser WS on /?orca-client=web still requires cookie
        let mut req = format!("{}/?orca-client=web", base.replacen("http", "ws", 1))
            .into_client_request()
            .unwrap();
        req.headers_mut().insert("origin", base.parse().unwrap());
        let err = connect_async(req).await.unwrap_err();
        assert!(matches!(
            err,
            tokio_tungstenite::tungstenite::Error::Http(r) if r.status() == StatusCode::UNAUTHORIZED
        ));
    }
}
