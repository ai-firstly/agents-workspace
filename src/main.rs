mod app;
mod auth;
mod config;
mod proxy;
mod t3_proxy;
mod routes {
    pub mod web;
}

#[tokio::main]
async fn main() {
    let port = std::env::var("PORT")
        .unwrap_or_else(|_| "8080".into())
        .parse::<u16>()
        .expect("PORT");
    assert!(port > 0 && port != 6768 && port != 3773);
    let app = app::configure(port).await;
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", port))
        .await
        .expect("public port");
    println!("Gateway listening on {port}");
    axum::serve(listener, app).await.unwrap()
}
