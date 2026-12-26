use crate::{
    auth::{self, Auth},
    config::Domains,
    routes,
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

pub struct Server {
    pub domains: Arc<Domains>,
    pub auth: Mutex<Auth>,
    pub client: reqwest::Client,
    pub pairing: tokio::sync::Mutex<()>,
    pub native_connections: Arc<Semaphore>,
    pub native_handshakes: Arc<Semaphore>,
    pub pending_native_offer: Mutex<Option<String>>,
}
#[derive(Clone)]
pub struct Origin(pub String);

pub fn is_websocket_upgrade(headers: &HeaderMap) -> bool {
    headers
        .get("upgrade")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("websocket"))
}

pub async fn configure(port: u16) -> axum::Router {
    let domains = Arc::new(Domains::load(port));
    let pass = std::env::var("ORCA_ADMIN_PASSWORD").expect("Missing ORCA_ADMIN_PASSWORD");
    configure_with(domains, &pass).await
}

pub(crate) async fn configure_with(domains: Arc<Domains>, pass: &str) -> axum::Router {
    let server_domains = domains.clone();
    let pass = pass.to_owned();
    // The outer guard restricts exact host:port and the probe path. Laravel
    // separately checks DNS names and otherwise trusts only APP_URL.
    let mut hosts: Vec<String> = domains
        .allowed
        .iter()
        .map(|s| url::Url::parse(s).unwrap().host_str().unwrap().to_owned())
        .collect();
    hosts.push("healthcheck.railway.app".into());
    let app = Application::configure()
        .with_middleware(move |middleware, _| {
            middleware.trust_hosts(hosts);
        })
        .with_env("APP_KEY", auth::random()[..32].to_owned())
        .with_env("APP_URL", domains.current())
        .with_env("APP_ENV", "production")
        .with_env("APP_DEBUG", "false")
        .with_services(move |app| {
            let server = Server {
                domains: server_domains,
                auth: Mutex::new(Auth::new(&pass)),
                client: reqwest::Client::builder()
                    .no_proxy()
                    .redirect(reqwest::redirect::Policy::none())
                    .timeout(Duration::from_secs(40))
                    .build()
                    .unwrap(),
                pairing: tokio::sync::Mutex::new(()),
                native_connections: Arc::new(Semaphore::new(MAX_NATIVE_CONNECTIONS)),
                native_handshakes: Arc::new(Semaphore::new(MAX_NATIVE_HANDSHAKES)),
                pending_native_offer: Mutex::new(None),
            };
            app.instance(server);
        })
        .with_routing(|routing, _| {
            routing.routes(routes::web::register);
        })
        .create();
    app.boot().await.expect("Laravel boot");
    app.into_router()
        .layer(axum::extract::DefaultBodyLimit::max(8192))
        .layer(middleware::from_fn_with_state(domains, guard))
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
    let origin = domains
        .allowed
        .iter()
        .find(|s| s.split_once("://").unwrap().1 == host);
    if origin.is_none() && !(health && host == "healthcheck.railway.app") {
        return StatusCode::MISDIRECTED_REQUEST.into_response();
    }
    let base = origin.cloned().unwrap_or_default();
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

    async fn spawn_test_gateway() -> (String, String, String, std::path::PathBuf) {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let base = format!("http://localhost:{port}");
        let second = format!("http://127.0.0.1:{port}");
        let file = std::env::temp_dir().join(format!("orca-sel-{}.json", auth::random()));
        let pass = auth::random();
        let domains = Arc::new(Domains::new(
            vec![base.clone(), second.clone()],
            file.clone(),
        ));
        let router = configure_with(domains, &pass).await;
        tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        (base, second, pass, file)
    }

    #[tokio::test]
    async fn gateway_security_boundaries_for_http_browser_and_native_ws() {
        let (base, second, _pass, file) = spawn_test_gateway().await;
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();

        // Unknown Host -> 421
        let res = client
            .get(format!("{second}/login"))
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
        let mut req = format!("{}/", second.replacen("http", "ws", 1))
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

        let _ = std::fs::remove_file(file);
    }
}
