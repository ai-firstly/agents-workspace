use axum::http::{HeaderMap, StatusCode};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, VecDeque},
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;

pub const TTL: u64 = 7 * 86400;
pub fn random() -> String {
    URL_SAFE_NO_PAD.encode(rand::random::<[u8; 32]>())
}

pub fn cookie_name(base: &str) -> &'static str {
    if base.starts_with("https:") {
        "__Host-orca"
    } else {
        "local-orca"
    }
}
pub fn cookie(base: &str, sid: &str, ttl: u64) -> String {
    let secure = if base.starts_with("https:") {
        "; Secure"
    } else {
        ""
    };
    format!(
        "{}={sid}; Path=/; HttpOnly; SameSite=Lax; Max-Age={ttl}{secure}",
        cookie_name(base)
    )
}
pub fn session_id(base: &str, h: &HeaderMap) -> String {
    let mut cookies = h
        .get_all("cookie")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|v| v.trim().split_once('='))
        .filter(|(name, _)| *name == cookie_name(base));
    match (cookies.next(), cookies.next()) {
        (Some((_, id)), None) if id.len() == 43 => id.to_owned(),
        _ => String::new(),
    }
}
struct Session {
    display_id: String,
    admin: bool,
    origin: String,
    expires: Instant,
    nonces: VecDeque<String>,
}
pub struct Auth {
    pass: [u8; 32],
    sessions: HashMap<String, Session>,
    login_forms: HashMap<String, (String, Instant)>,
    failures: VecDeque<Instant>,
    tickets: HashMap<String, (String, Instant)>,
}
impl Auth {
    pub fn new(pass: &str) -> Self {
        assert!(
            pass.len() >= 32 && pass.len() <= 256 && pass.bytes().all(|b| b.is_ascii_graphic()),
            "Supply a random ORCA_ADMIN_PASSWORD (32-256 printable ASCII, no spaces)"
        );
        Self {
            pass: Sha256::digest(pass).into(),
            sessions: HashMap::new(),
            tickets: HashMap::new(),
            login_forms: HashMap::new(),
            failures: VecDeque::new(),
        }
    }
    pub fn challenge(&mut self, origin: &str) -> String {
        self.login_forms.retain(|_, (_, t)| *t > Instant::now());
        if self.login_forms.len() >= 2048 {
            self.login_forms.clear()
        }
        let id = random();
        self.login_forms.insert(
            id.clone(),
            (origin.to_owned(), Instant::now() + Duration::from_secs(600)),
        );
        id
    }
    pub fn login(&mut self, origin: &str, csrf: &str, pass: &str) -> Result<String, StatusCode> {
        let now = Instant::now();
        self.failures
            .retain(|t| now.duration_since(*t) < Duration::from_secs(60));
        if !self
            .login_forms
            .remove(csrf)
            .is_some_and(|(o, e)| o == origin && e > now)
        {
            return Err(StatusCode::FORBIDDEN);
        }
        if self.failures.len() >= 15 {
            return Err(StatusCode::TOO_MANY_REQUESTS);
        }
        if !bool::from(self.pass.ct_eq(&Sha256::digest(pass))) {
            self.failures.push_back(now);
            return Err(StatusCode::UNAUTHORIZED);
        }
        Ok(self.create(origin, true))
    }
    pub fn admin(&self, base: &str, id: &str) -> bool {
        self.valid(base, id) && self.sessions[id].admin
    }
    pub fn invite(&mut self, base: &str) -> String {
        let ticket = random();
        self.tickets
            .retain(|_, (_, expiry)| *expiry > Instant::now());
        self.tickets.insert(
            ticket.clone(),
            (base.to_owned(), Instant::now() + Duration::from_secs(120)),
        );
        ticket
    }
    pub fn redeem(&mut self, base: &str, ticket: &str) -> Option<String> {
        let (origin, expiry) = self.tickets.get(ticket)?;
        if origin != base || *expiry <= Instant::now() {
            return None;
        }
        self.tickets.remove(ticket);
        Some(self.create(base, false))
    }
    pub fn expire_invites(&mut self) {
        self.tickets.clear()
    }
    fn create(&mut self, origin: &str, admin: bool) -> String {
        let now = Instant::now();
        let sid = random();
        self.sessions.retain(|_, v| v.expires > now);
        self.sessions.insert(
            sid.clone(),
            Session {
                display_id: random()[..12].to_owned(),
                admin,
                origin: origin.to_owned(),
                expires: now + Duration::from_secs(TTL),
                nonces: VecDeque::new(),
            },
        );
        sid
    }
    pub fn valid(&self, origin: &str, sid: &str) -> bool {
        self.sessions
            .get(sid)
            .is_some_and(|s| s.origin == origin && s.expires > Instant::now())
    }
    pub fn issue(&mut self, origin: &str, sid: &str) -> Option<String> {
        if !self.valid(origin, sid) {
            return None;
        }
        let s = self.sessions.get_mut(sid)?;
        let token = random();
        if s.nonces.len() >= 32 {
            s.nonces.pop_front();
        }
        s.nonces.push_back(token.clone());
        Some(token)
    }
    pub fn take(&mut self, origin: &str, sid: &str, token: &str) -> bool {
        if !self.valid(origin, sid) {
            return false;
        }
        let s = self.sessions.get_mut(sid).unwrap();
        let Some(index) = s.nonces.iter().position(|nonce| nonce == token) else {
            return false;
        };
        s.nonces.remove(index);
        true
    }
    // Public handles are independent of the bearer cookie. Never send sid
    // back in page content, including to an authenticated administrator.
    pub fn browsers(&self, current: &str) -> Vec<(&str, &str, bool, u64, bool)> {
        let now = Instant::now();
        let mut rows: Vec<_> = self
            .sessions
            .iter()
            .filter(|(_, s)| s.expires > now)
            .map(|(sid, s)| {
                (
                    s.display_id.as_str(),
                    s.origin.as_str(),
                    s.admin,
                    TTL.saturating_sub((s.expires - now).as_secs()),
                    sid == current,
                )
            })
            .collect();
        rows.sort_unstable_by_key(|row| (!row.4, row.3, row.0));
        rows
    }
    pub fn revoke(&mut self, current: &str, device: &str) {
        self.sessions
            .retain(|sid, s| sid == current || s.display_id != device);
    }
    pub fn logout(&mut self, sid: &str, all: bool) {
        if all {
            self.sessions.clear();
            self.expire_invites()
        } else {
            self.sessions.remove(sid);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn invite_expiry_replay_and_revocation() {
        let mut a = Auth::new(&random());
        let t = a.invite("a");
        assert!(a.redeem("b", &t).is_none());
        let sid = a.redeem("a", &t).unwrap();
        assert!(!a.admin("a", &sid));
        assert!(a.redeem("a", &t).is_none());
        let id = a.browsers("other")[0].0.to_owned();
        assert!(!sid.contains(&id));
        a.revoke("other", &id);
        assert!(!a.valid("a", &sid));
        let old = a.invite("a");
        a.tickets.get_mut(&old).unwrap().1 = Instant::now();
        assert!(a.redeem("a", &old).is_none());
        let t = a.invite("a");
        a.expire_invites();
        assert!(a.redeem("a", &t).is_none());
    }
    #[test]
    fn login_throttle_and_cookie_flags() {
        let pass = random();
        let mut a = Auth::new(&pass);
        for _ in 0..15 {
            let nonce = a.challenge("a");
            assert_eq!(a.login("a", &nonce, "no"), Err(StatusCode::UNAUTHORIZED));
        }
        let nonce = a.challenge("a");
        assert_eq!(
            a.login("a", &nonce, &pass),
            Err(StatusCode::TOO_MANY_REQUESTS)
        );
        let cookie = cookie("https://server.test", "test", TTL);
        for marker in [
            "__Host-orca=",
            "HttpOnly",
            "Secure",
            "SameSite=Lax",
            "Path=/",
        ] {
            assert!(cookie.contains(marker))
        }
        assert!(!cookie.contains("Domain="));
    }
    #[test]
    fn single_use_and_host_scoping() {
        let pass = random();
        let mut a = Auth::new(&pass);
        let c = a.challenge("a");
        let s = a.login("a", &c, &pass).unwrap();
        assert!(a.login("a", &c, &pass).is_err());
        assert!(!a.valid("b", &s));
        let nonce = a.issue("a", &s).unwrap();
        assert!(a.take("a", &s, &nonce));
        assert!(!a.take("a", &s, &nonce));
        a.logout(&s, true);
        assert!(!a.valid("a", &s));
    }
}
