use crate::{
    app::{Origin, Server},
    auth::{TTL, cookie, session_id},
    proxy, t3_proxy,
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
    r.get("/control/t3/status", t3_status);
    r.get("/login", login);
    r.get("/join", join);
    r.get("/portal.js", script);
    r.get("/healthz", health);
    r.get("/web-index.html", workspace);
    r.post("/login", sign_in);
    r.post("/redeem", redeem);
    r.post("/pair", pair);
    r.post("/control/invite", invite);
    r.post("/control/native-pair", native_pair);
    r.post("/control/t3/pair", t3_pair);
    r.post("/control/t3/revoke-pairing", t3_revoke_pairing);
    r.post("/control/t3/revoke-session", t3_revoke_session);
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

fn render_t3_pairings(pairings: Result<Vec<t3_proxy::T3Pairing>, Code>) -> String {
    match pairings {
        Err(_) => {
            r#"<p class="empty">T3 Code 未使用配对链接暂不可用，请待服务就绪后刷新控制台。</p>"#
                .to_owned()
        }
        Ok(list) if list.is_empty() => {
            r#"<p class="empty">当前没有未使用的 T3 Code 配对链接。</p>"#.to_owned()
        }
        Ok(list) => list
            .into_iter()
            .map(|p| {
                let label = escape_html(p.label.as_deref().unwrap_or("未命名配对链接"));
                let expires = escape_html(&p.expires_at);
                let id = escape_html(&p.id);
                format!(
                    r#"<div class="row"><div><b>{label} · 未使用</b><p>过期时间：{expires} · <code>{id}</code></p></div><button name="value" value="{id}">撤销</button></div>"#
                )
            })
            .collect(),
    }
}

fn render_t3_sessions(sessions: Result<Vec<t3_proxy::T3Session>, Code>) -> String {
    match sessions {
        Err(_) => {
            r#"<p class="empty">T3 Code 已授权会话列表暂不可用，请待服务就绪后刷新控制台。</p>"#
                .to_owned()
        }
        Ok(list) if list.is_empty() => {
            r#"<p class="empty">当前没有活跃的 T3 Code 会话。</p>"#.to_owned()
        }
        Ok(list) => list
            .into_iter()
            .map(|s| {
                let client = s.client.as_ref();
                let label = client
                    .and_then(|c| c.label.as_deref())
                    .or(s.subject.as_deref())
                    .unwrap_or("T3 Code 客户端");
                let mut meta = Vec::new();
                if let Some(c) = client {
                    if let Some(v) = c.os.as_deref() {
                        meta.push(v);
                    }
                    if let Some(v) = c.browser.as_deref() {
                        meta.push(v);
                    }
                    if let Some(v) = c.device_type.as_deref() {
                        meta.push(v);
                    }
                }
                let state = if s.connected == Some(true) {
                    "在线"
                } else {
                    "已授权"
                };
                let label_esc = escape_html(label);
                let method_esc = escape_html(&s.method);
                let meta_esc = escape_html(&meta.join(" / "));
                let detail = if meta_esc.is_empty() {
                    method_esc
                } else {
                    format!("{meta_esc} · {method_esc}")
                };
                let last = s
                    .last_connected_at
                    .as_deref()
                    .or(s.issued_at.as_deref())
                    .map(escape_html)
                    .unwrap_or_else(|| "未知".to_owned());
                let id = escape_html(&s.session_id);
                format!(
                    r#"<div class="row"><div><b>{label_esc} · {state}</b><p>{detail} · 最近活跃 {last} · <code>{id}</code></p></div><button name="value" value="{id}">撤销</button></div>"#
                )
            })
            .collect(),
    }
}

fn render_t3_workspace_card(t3_origin: &str, same_origin: bool) -> String {
    let t3_origin_esc = escape_html(t3_origin);
    let host_note = if same_origin {
        "统一域名根路径访问，状态独立保存在 <code>/data/home/.t3</code>，与 Orca 网关会话分开管理。"
    } else {
        "独立域名访问，状态保存在 <code>/data/home/.t3</code>，与 Orca 网关会话互不影响。"
    };
    format!(
        r#"<article class="workspace-card t3-card">
<div class="ws-head">
<div class="ws-title"><span class="ws-badge ws-badge-t3" aria-hidden="true">T3</span><div><h2>T3 Code</h2><span class="ws-role">网页端 · 桌面端 · 手机端</span></div></div>
<a class="ws-launch" href="{t3_origin_esc}">打开 ↗</a>
</div>
<div class="ws-url"><a href="{t3_origin_esc}">{t3_origin_esc}</a><button data-copy type="button">复制</button></div>

<div class="ws-block">
<h3>配对链接（网页 / 桌面端 / 手机端）</h3>
<p>{host_note}</p>
<button id="generate-t3" class="primary primary-t3" data-base="{t3_origin_esc}" type="button">生成 T3 配对链接</button>
<p class="hint">10 分钟有效 · 仅可使用一次 · 每台设备或 Peer Link 需各自生成</p>
<div id="t3-offer" hidden>
<img alt="T3 Code 一次性配对二维码" id="t3-qr">
<div class="row"><div><b>目标地址（凭据已隐藏）</b><p id="t3-endpoint" role="status"></p></div><button id="copy-t3-url" type="button">复制网页链接</button></div>
<div class="row"><div><b>桌面端 / 手机端（<code>t3code://pair</code>）</b><p>打开 T3 Code 客户端粘贴或扫码连接。</p></div><button id="copy-t3-app" type="button">复制 App 链接</button></div>
<p class="hint">像密码一样妥善保管，勿分享给他人；离开本页后自动清除。</p>
</div>
</div>

<div class="ws-block ws-meta">
<h3>连接方式与共享目录</h3>
<ul class="ws-guide">
<li><b>网页端</b>：打开生成的网页链接或扫描二维码登录。</li>
<li><b>桌面端 / 手机端</b>：粘贴 <code>t3code://pair</code> 链接或配对码；添加远端后端与 Peer Link 请分别生成新码。</li>
<li><b>共享工作区</b>：与 Orca 共享 <code>/data/home/projects/workspace</code> 与 CLI 登录态（<code>~/.codex</code>、<code>~/.claude</code>），并行操作建议分目录或使用 Git worktree。</li>
</ul>
</div>
</article>"#
    )
}

fn render_t3_sessions_card(
    token: &str,
    pairings: Result<Vec<t3_proxy::T3Pairing>, Code>,
    sessions: Result<Vec<t3_proxy::T3Session>, Code>,
) -> String {
    let count = match (&pairings, &sessions) {
        (Ok(p), Ok(s)) => format!("{} 链接 / {} 会话", p.len(), s.len()),
        (Ok(p), Err(_)) => format!("{} 链接", p.len()),
        (Err(_), Ok(s)) => format!("{} 会话", s.len()),
        (Err(_), Err(_)) => "暂不可用".to_owned(),
    };
    let pairings_html = render_t3_pairings(pairings);
    let sessions_html = render_t3_sessions(sessions);
    format!(
        r#"<article class="t3-sessions"><details><summary><span>T3 Code 配对链接与已授权会话</span><em class="count">{count}</em></summary>
<p>记录持久化在 <code>/data/home/.t3</code> 中，不受服务重启影响；撤销后立即断开连接并失效。</p>
<h3 class="subhead">未使用配对链接</h3>
<form action="/control/t3/revoke-pairing" method="post"><input name="csrf" type="hidden" value="{token}">{pairings_html}</form>
<h3 class="subhead">已授权会话</h3>
<form action="/control/t3/revoke-session" method="post"><input name="csrf" type="hidden" value="{token}">{sessions_html}</form>
</details></article>"#
    )
}

async fn control(s: App, Extension(Origin(base)): Extension<Origin>, h: HeaderMap) -> Reply {
    let id = session_id(&base, &h);
    let (token, devices, device_count) = {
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
        let browsers = auth.browsers(&id);
        let device_count = browsers.len();
        let devices = browsers.into_iter()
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
        (token, devices, device_count)
    };
    let runtime_list = proxy::devices(&s).await;
    let runtime_count = match &runtime_list {
        Ok(list) => list.len().to_string(),
        Err(_) => "暂不可用".to_owned(),
    };
    let runtime_devices = render_runtime_devices(runtime_list);
    let t3_origin = s.domains.t3_origin.as_deref();
    let origin = s.domains.origin();
    let (
        hero_class,
        orca_status,
        hero_t3_status,
        hero_subtitle,
        hero_t3_action,
        workspaces_class,
        t3_workspace_card,
        quick_grid_class,
        t3_quick_link,
        session_summary,
        runtime_grid_class,
        t3_sessions_card,
        footer_note,
    ) = if let Some(t3_url) = t3_origin {
        let (t3_ready, t3_pairings, t3_sessions) = tokio::join!(
            t3_proxy::ready(&s),
            t3_proxy::pairings(&s),
            t3_proxy::sessions(&s)
        );
        let t3_url_esc = escape_html(t3_url);
        let badge_class = if t3_ready { "online" } else { "" };
        let badge_text = if t3_ready {
            "T3 Code 在线"
        } else {
            "T3 Code 正在启动"
        };
        (
            "",
            "正在检查 Orca",
            format!(r#"<strong id="t3-live" class="{badge_class}">{badge_text}</strong>"#),
            "Orca 与 T3 Code 共享 /data/home/projects/workspace 与 CLI 登录态".to_owned(),
            format!(
                r#"<a class="open open-t3" href="{t3_url_esc}">打开 T3 Code <span>↗</span></a>"#
            ),
            "workspaces",
            render_t3_workspace_card(t3_url, s.domains.same_origin_t3()),
            "quick-grid",
            format!(
                r#"<div class="link-item"><div><b>T3 Code 网页端</b><a href="{t3_url_esc}">{t3_url_esc}</a></div><button data-copy type="button">复制</button></div>"#
            ),
            "网关会话与两端持久化运行时记录分开管理，互不影响",
            "runtime-grid",
            render_t3_sessions_card(&token, t3_pairings, t3_sessions),
            "浏览器会话最长 7 天，重启后需重登；Orca 与 T3 Code 配对分别持久化保存，需在上方单独撤销。",
        )
    } else {
        (
            "hero-solo",
            "正在检查服务",
            String::new(),
            escape_html(&origin),
            String::new(),
            "workspaces solo",
            String::new(),
            "quick-grid cols-2",
            String::new(),
            "网关会话与 Orca 持久化运行时记录分开管理",
            "runtime-grid solo",
            String::new(),
            "浏览器会话最长 7 天，重启后需重登；原生 Orca 配对持久化保存，需在上方单独撤销。",
        )
    };
    page(
        &include_str!("../../resources/control.html")
            .replace("@hero_class", hero_class)
            .replace("@orca_status", orca_status)
            .replace("@hero_t3_status", &hero_t3_status)
            .replace("@hero_subtitle", &hero_subtitle)
            .replace("@hero_t3_action", &hero_t3_action)
            .replace("@workspaces_class", workspaces_class)
            .replace("@t3_workspace_card", &t3_workspace_card)
            .replace("@quick_grid_class", quick_grid_class)
            .replace("@t3_quick_link", &t3_quick_link)
            .replace("@session_summary", session_summary)
            .replace("@runtime_grid_class", runtime_grid_class)
            .replace("@t3_sessions_card", &t3_sessions_card)
            .replace("@device_count", &device_count.to_string())
            .replace("@runtime_count", &runtime_count)
            .replace("@devices", &devices)
            .replace("@runtime_devices", &runtime_devices)
            .replace("@footer_note", footer_note)
            .replace("@token", &token)
            .replace("@origin", &origin),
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
    Ok(goto("/control"))
}

async fn t3_status(s: App, Extension(Origin(base)): Extension<Origin>, h: HeaderMap) -> Reply {
    let id = session_id(&base, &h);
    if !s.auth.lock().unwrap().admin(&base, &id) {
        return reply(Code::FORBIDDEN);
    }
    let enabled = s.domains.t3_origin.is_some();
    let ready = if enabled {
        t3_proxy::ready(&s).await
    } else {
        false
    };
    reply(Json(
        serde_json::json!({"enabled": enabled, "ready": ready}),
    ))
}

async fn t3_pair(
    s: App,
    Extension(Origin(base)): Extension<Origin>,
    h: HeaderMap,
    Form(d): Form<Action>,
) -> Result<Reply, Code> {
    let id = authorize(&s, &base, &h, &d, true)?;
    let t3_origin = s.domains.t3_origin.clone().ok_or(Code::NOT_FOUND)?;
    if d.value.as_deref() != Some(t3_origin.as_str()) {
        return Err(Code::CONFLICT);
    }
    let offer = t3_proxy::pair(&s, &t3_origin).await?;
    let token = {
        let mut auth = s.auth.lock().unwrap();
        if auth.admin(&base, &id) {
            auth.issue(&base, &id)
        } else {
            None
        }
    };
    let Some(token) = token else {
        let _ = t3_proxy::revoke_pairing(&s, &offer.id).await;
        return Err(Code::FORBIDDEN);
    };
    let svg = qrcode::QrCode::new(offer.pair_url.as_bytes())
        .map_err(|_| Code::INTERNAL_SERVER_ERROR)?
        .render::<qrcode::render::svg::Color>()
        .build();
    Ok(reply(Json(serde_json::json!({
        "id": offer.id,
        "pairUrl": offer.pair_url,
        "appUrl": offer.app_url,
        "target": t3_origin,
        "expiresAt": offer.expires_at,
        "qr": svg,
        "csrf": token
    }))))
}

async fn t3_revoke_pairing(
    s: App,
    Extension(Origin(base)): Extension<Origin>,
    h: HeaderMap,
    Form(d): Form<Action>,
) -> Result<Reply, Code> {
    authorize(&s, &base, &h, &d, true)?;
    if s.domains.t3_origin.is_none() {
        return Err(Code::NOT_FOUND);
    }
    let pairing_id = d.value.ok_or(Code::BAD_REQUEST)?;
    t3_proxy::revoke_pairing(&s, &pairing_id).await?;
    Ok(goto("/control"))
}

async fn t3_revoke_session(
    s: App,
    Extension(Origin(base)): Extension<Origin>,
    h: HeaderMap,
    Form(d): Form<Action>,
) -> Result<Reply, Code> {
    authorize(&s, &base, &h, &d, true)?;
    if s.domains.t3_origin.is_none() {
        return Err(Code::NOT_FOUND);
    }
    let session = d.value.ok_or(Code::BAD_REQUEST)?;
    t3_proxy::revoke_session(&s, &session).await?;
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
        let target = s.domains.origin();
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
    let target = s.domains.origin();
    if d.value.as_deref() != Some(&target) {
        return Err(Code::CONFLICT);
    }
    let offer = proxy::pair(&s, &target).await?;
    let token = {
        let mut auth = s.auth.lock().unwrap();
        if auth.admin(&base, &id) {
            auth.issue(&base, &id)
        } else {
            None
        }
    };
    let Some(token) = token else {
        let _ = proxy::revoke_device(&s, &offer.device_id).await;
        return Err(Code::FORBIDDEN);
    };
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
    let offer = proxy::pair(&s, &base).await?;
    if !s.auth.lock().unwrap().valid(&base, &id) {
        return Err(Code::FORBIDDEN);
    }
    Ok(reply(offer.pairing_url))
}
async fn workspace(s: App, Extension(Origin(base)): Extension<Origin>, h: HeaderMap) -> Reply {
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
