use crate::{
    app::{Origin, Server},
    auth::{TTL, cookie, session_id},
    proxy,
};
use axum::{
    Json,
    extract::{Extension, Form, Request},
    http::{HeaderMap, StatusCode as Code, header},
    response::{Html, IntoResponse, Redirect, Response},
};
use laravel::{container::Inject, http::Response as Reply, routing::Router};
use serde::Deserialize;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn register(r: &mut Router) {
    r.get("/", root);
    r.get("/control", control);
    r.get("/login", login);
    r.get("/join", join);
    r.get("/portal.js", script);
    r.get("/healthz", health);
    r.get("/web-index.html", workspace);
    r.post("/login", sign_in);
    r.post("/redeem", redeem);
    r.post("/pair", pair);
    r.post("/control/domain", domain);
    r.post("/control/invite", invite);
    r.post("/control/native-pair", native_pair);
    r.post("/logout", logout);
    r.post("/control/revoke", revoke);
    r.post("/control/revoke-runtime", revoke_runtime);
    r.fallback(asset);
}

type App = Inject<Server>;
fn reply(body: impl IntoResponse) -> Reply {
    Reply::from_http(body.into_response())
}
fn page(t: &str) -> Reply {
    reply(Html(
        t.replace("@style", include_str!("../../resources/style.css")),
    ))
}
fn goto(path: &str) -> Reply {
    reply(Redirect::to(path))
}
fn session(base: &str, sid: &str, path: &str) -> Reply {
    let mut r = Redirect::to(path).into_response();
    r.headers_mut().insert(
        header::SET_COOKIE,
        cookie(base, sid, if sid.is_empty() { 0 } else { TTL })
            .parse()
            .unwrap(),
    );
    Reply::from_http(r)
}

pub(crate) fn escape_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn format_elapsed_ms(now_ms: u64, ts_ms: u64) -> String {
    let seconds = now_ms.saturating_sub(ts_ms) / 1000;
    match seconds {
        0..60 => "刚刚".to_owned(),
        60..3600 => format!("{} 分钟前", seconds / 60),
        3600..86400 => format!("{} 小时前", seconds / 3600),
        _ => format!("{} 天前", seconds / 86400),
    }
}

async fn health(server: App) -> Code {
    if proxy::ready(&server).await {
        Code::OK
    } else {
        Code::SERVICE_UNAVAILABLE
    }
}
async fn script() -> Reply {
    reply((
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        include_str!("../../resources/portal.js"),
    ))
}
async fn join() -> Reply {
    page(include_str!("../../resources/join.html"))
}

async fn root(s: App, Extension(Origin(base)): Extension<Origin>, req: Request) -> Reply {
    if req.headers().contains_key(header::UPGRADE) {
        if req.headers().contains_key(header::ORIGIN) || req.uri().query().is_some() {
            if req.uri().query() != Some("orca-client=web") {
                return reply(Code::BAD_REQUEST);
            }
            let sid = session_id(&base, req.headers());
            if !s.auth.lock().unwrap().valid(&base, &sid) {
                return reply(Code::UNAUTHORIZED);
            }
            return upstream(proxy::upgrade(s, base, sid, req).await);
        }
        return upstream(proxy::upgrade_native(s, req).await);
    }
    goto("/control")
}
fn upstream(r: Result<Response, Code>) -> Reply {
    match r {
        Ok(r) => Reply::from_http(r),
        Err(c) => reply(c),
    }
}

async fn login(s: App, Extension(Origin(base)): Extension<Origin>, headers: HeaderMap) -> Reply {
    let sid = session_id(&base, &headers);
    if s.auth.lock().unwrap().admin(&base, &sid) {
        return goto("/control");
    }
    login_page(&s, &base, "")
}
fn login_page(s: &Server, base: &str, error: &str) -> Reply {
    let token = s.auth.lock().unwrap().challenge(base);
    page(
        &include_str!("../../resources/login.html")
            .replace("@token", &token)
            .replace("@error", error)
            .replace("@base", base),
    )
}
#[derive(Deserialize)]
struct Login {
    password: String,
    csrf: String,
}
async fn sign_in(
    s: App,
    Extension(Origin(base)): Extension<Origin>,
    Form(data): Form<Login>,
) -> Reply {
    let result = s
        .auth
        .lock()
        .unwrap()
        .login(&base, &data.csrf, &data.password);
    match result {
        Ok(sid) => session(&base, &sid, "/control"),
        Err(c) => {
            let text = match c {
                Code::TOO_MANY_REQUESTS => "尝试次数过多，请稍后再试。",
                Code::UNAUTHORIZED => "口令不正确，请重试。",
                _ => "登录表单已失效，请重试。",
            };
            let r = login_page(&s, &base, text);
            reply((c, r))
        }
    }
}

fn render_runtime_devices(devices: Result<Vec<proxy::RuntimeDevice>, Code>) -> String {
    match devices {
        Err(_) => {
            r#"<p class="empty">运行时设备列表暂不可用，请待服务就绪后刷新控制台。</p>"#.to_owned()
        }
        Ok(list) if list.is_empty() => {
            r#"<p class="empty">当前没有已配对的 Orca 运行时设备或未使用访问链接。</p>"#.to_owned()
        }
        Ok(list) => {
            let now_ms = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0);
            list.into_iter()
                .map(|d| {
                    let status = if d.last_seen_at.is_some() {
                        "已配对"
                    } else {
                        "未使用链接"
                    };
                    let scope = if d.scope == "mobile" {
                        "移动端"
                    } else {
                        "工作区运行时"
                    };
                    let time_desc = match d.last_seen_at {
                        Some(seen) => format!(
                            "创建于 {} · 最近活跃 {}",
                            format_elapsed_ms(now_ms, d.paired_at),
                            format_elapsed_ms(now_ms, seen)
                        ),
                        None => format!("创建于 {} · 尚未连接", format_elapsed_ms(now_ms, d.paired_at)),
                    };
                    let name = escape_html(&d.name);
                    let id = escape_html(&d.device_id);
                    format!(
                        r#"<div class="row"><div><b>{name} · {status}</b><p>{scope} · {time_desc} · <code>{id}</code></p></div><button name="value" value="{id}">撤销</button></div>"#
                    )
                })
                .collect()
        }
    }
}

async fn control(s: App, Extension(Origin(base)): Extension<Origin>, h: HeaderMap) -> Reply {
    let id = session_id(&base, &h);
    let (token, devices) = {
        let mut auth = s.auth.lock().unwrap();
        if !auth.valid(&base, &id) {
            return goto("/login");
        }
        let Some(token) = auth.issue(&base, &id) else {
            return reply(Code::UNAUTHORIZED);
        };
        if !auth.admin(&base, &id) {
            return reply((
                Code::FORBIDDEN,
                page(&include_str!("../../resources/guest.html").replace("@token", &token)),
            ));
        }
        let devices = auth.browsers(&id).into_iter()
            .map(|(device,origin,admin,seconds,current)| {
                let role = if admin {"管理员"} else {"工作区"};
                let elapsed = match seconds {
                    0..60 => "刚刚".to_owned(),
                    60..3600 => format!("{} 分钟前", seconds / 60),
                    _ => format!("{} 小时前", seconds / 3600)
                };
                let action = if current {
                    String::from("<b>本机</b>")
                } else {
                    format!(r#"<button name="value" value="{device}">撤销</button>"#)
                };
                format!(r#"<div class="row"><div><b>{role} · {elapsed}登录</b><p>{origin} · {device}</p></div>{action}</div>"#)
            })
            .collect::<String>();
        (token, devices)
    };
    let runtime_devices = render_runtime_devices(proxy::devices(&s).await);
    let selected = s.domains.current();
    let choices = s
        .domains
        .allowed
        .iter()
        .map(|d| {
            format!(
                "<option {}>{d}</option>",
                if d == &selected { "selected" } else { "" }
            )
        })
        .collect::<String>();
    page(
        &include_str!("../../resources/control.html")
            .replace("@devices", &devices)
            .replace("@runtime_devices", &runtime_devices)
            .replace("@token", &token)
            .replace("@choices", &choices)
            .replace("@selected", &selected)
            .replace("@current", &base)
            .replace(
                "@disabled",
                if s.domains.allowed.len() == 1 {
                    "disabled"
                } else {
                    ""
                },
            ),
    )
}

#[derive(Deserialize)]
struct Action {
    csrf: String,
    value: Option<String>,
}
fn authorize(
    s: &Server,
    base: &str,
    h: &HeaderMap,
    data: &Action,
    admin: bool,
) -> Result<String, Code> {
    let id = session_id(base, h);
    let mut auth = s.auth.lock().unwrap();
    if (admin && !auth.admin(base, &id)) || !auth.take(base, &id, &data.csrf) {
        return Err(Code::FORBIDDEN);
    }
    Ok(id)
}
async fn domain(
    s: App,
    Extension(Origin(base)): Extension<Origin>,
    h: HeaderMap,
    Form(d): Form<Action>,
) -> Result<Reply, Code> {
    authorize(&s, &base, &h, &d, true)?;
    let value = d.value.ok_or(Code::BAD_REQUEST)?;
    s.domains.set(&value).map_err(|e| {
        if e.kind() == std::io::ErrorKind::InvalidInput {
            Code::BAD_REQUEST
        } else {
            Code::INTERNAL_SERVER_ERROR
        }
    })?;
    s.auth.lock().unwrap().expire_invites();
    let pending_id = s.pending_native_offer.lock().unwrap().take();
    if let Some(device_id) = pending_id
        && let Ok(list) = proxy::devices(&s).await
        && list
            .iter()
            .any(|dev| dev.device_id == device_id && dev.last_seen_at.is_none())
    {
        let _ = proxy::revoke_device(&s, &device_id).await;
    }
    Ok(goto("/control"))
}
async fn revoke(
    s: App,
    Extension(Origin(base)): Extension<Origin>,
    h: HeaderMap,
    Form(d): Form<Action>,
) -> Result<Reply, Code> {
    let id = authorize(&s, &base, &h, &d, true)?;
    s.auth
        .lock()
        .unwrap()
        .revoke(&id, &d.value.ok_or(Code::BAD_REQUEST)?);
    Ok(goto("/control"))
}

async fn revoke_runtime(
    s: App,
    Extension(Origin(base)): Extension<Origin>,
    h: HeaderMap,
    Form(d): Form<Action>,
) -> Result<Reply, Code> {
    authorize(&s, &base, &h, &d, true)?;
    let device_id = d.value.ok_or(Code::BAD_REQUEST)?;
    proxy::revoke_device(&s, &device_id).await?;
    let mut pending = s.pending_native_offer.lock().unwrap();
    if pending.as_deref() == Some(device_id.as_str()) {
        *pending = None;
    }
    Ok(goto("/control"))
}

async fn logout(
    s: App,
    Extension(Origin(base)): Extension<Origin>,
    h: HeaderMap,
    Form(d): Form<Action>,
) -> Result<Reply, Code> {
    let all = d.value.as_deref() == Some("all");
    let id = authorize(&s, &base, &h, &d, all)?;
    s.auth.lock().unwrap().logout(&id, all);
    Ok(session(&base, "", "/login"))
}
async fn invite(
    s: App,
    Extension(Origin(base)): Extension<Origin>,
    h: HeaderMap,
    Form(d): Form<Action>,
) -> Result<Reply, Code> {
    let id = authorize(&s, &base, &h, &d, true)?;
    let (link, token) = {
        let mut auth = s.auth.lock().unwrap();
        let target = s.domains.current();
        if d.value.as_deref() != Some(&target) {
            return Err(Code::CONFLICT);
        }
        let ticket = auth.invite(&target);
        (
            format!("{target}/join#{ticket}"),
            auth.issue(&base, &id).ok_or(Code::FORBIDDEN)?,
        )
    };
    let svg = qrcode::QrCode::new(link.as_bytes())
        .map_err(|_| Code::INTERNAL_SERVER_ERROR)?
        .render::<qrcode::render::svg::Color>()
        .build();
    Ok(reply(Json(
        serde_json::json!({"link":link,"qr":svg,"csrf":token}),
    )))
}

async fn native_pair(
    s: App,
    Extension(Origin(base)): Extension<Origin>,
    h: HeaderMap,
    Form(d): Form<Action>,
) -> Result<Reply, Code> {
    let id = authorize(&s, &base, &h, &d, true)?;
    let target = s.domains.current();
    if d.value.as_deref() != Some(&target) {
        return Err(Code::CONFLICT);
    }
    let offer = proxy::pair(&s, &target).await?;
    let token = {
        let mut auth = s.auth.lock().unwrap();
        if auth.admin(&base, &id) && s.domains.current() == target {
            auth.issue(&base, &id)
        } else {
            None
        }
    };
    let Some(token) = token else {
        let _ = proxy::revoke_device(&s, &offer.device_id).await;
        return Err(Code::FORBIDDEN);
    };
    *s.pending_native_offer.lock().unwrap() = Some(offer.device_id.clone());
    Ok(reply(Json(serde_json::json!({
        "link": offer.pairing_url,
        "endpoint": offer.endpoint,
        "target": target,
        "deviceId": offer.device_id,
        "csrf": token
    }))))
}

#[derive(Deserialize)]
struct Ticket {
    ticket: String,
}
async fn redeem(
    s: App,
    Extension(Origin(base)): Extension<Origin>,
    h: HeaderMap,
    Form(d): Form<Ticket>,
) -> Result<Reply, Code> {
    let mut a = s.auth.lock().unwrap();
    if base != s.domains.current() {
        return Err(Code::FORBIDDEN);
    }
    let id = a.redeem(&base, &d.ticket).ok_or(Code::FORBIDDEN)?;
    if a.admin(&base, &session_id(&base, &h)) {
        a.logout(&id, false);
        return Ok(reply(Code::NO_CONTENT));
    }
    Ok(reply((
        [(header::SET_COOKIE, cookie(&base, &id, TTL))],
        Code::NO_CONTENT,
    )))
}
async fn pair(
    s: App,
    Extension(Origin(base)): Extension<Origin>,
    h: HeaderMap,
    Form(d): Form<Action>,
) -> Result<Reply, Code> {
    let id = authorize(&s, &base, &h, &d, false)?;
    if s.domains.current() != base {
        return Err(Code::FORBIDDEN);
    }
    let offer = proxy::pair(&s, &base).await?;
    if !s.auth.lock().unwrap().valid(&base, &id) || s.domains.current() != base {
        return Err(Code::FORBIDDEN);
    }
    Ok(reply(offer.pairing_url))
}
async fn workspace(s: App, Extension(Origin(base)): Extension<Origin>, h: HeaderMap) -> Reply {
    let active = s.domains.current();
    if base != active {
        return goto(&format!("{active}/web-index.html#"));
    }
    let id = session_id(&base, &h);
    let nonce = s.auth.lock().unwrap().issue(&base, &id);
    let Some(nonce) = nonce else {
        return goto("/login");
    };
    upstream(proxy::web(&s, &nonce).await)
}
async fn asset(s: App, Extension(Origin(base)): Extension<Origin>, req: Request) -> Reply {
    if !s
        .auth
        .lock()
        .unwrap()
        .valid(&base, &session_id(&base, req.headers()))
    {
        return reply(Code::UNAUTHORIZED);
    }
    upstream(proxy::asset(&s, req.uri().path(), req.headers()).await)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_html_special_chars() {
        assert_eq!(
            escape_html(r#"<script>"&'test'</script>"#),
            "&lt;script&gt;&quot;&amp;&#39;test&#39;&lt;/script&gt;"
        );
    }
}
