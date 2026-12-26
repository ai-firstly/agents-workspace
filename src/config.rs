use std::{env, fs, io, path::PathBuf, sync::RwLock};
use url::Url;

pub struct Domains {
    pub allowed: Vec<String>,
    pub t3_origin: Option<String>,
    selected: RwLock<String>,
    file: PathBuf,
}

fn valid_dns_labels(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 253
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

pub fn host_of(origin: &str) -> &str {
    origin.split_once("://").unwrap().1
}

pub fn canonical(s: &str, production: bool) -> Option<String> {
    let s = s.strip_suffix('/').unwrap_or(s);
    let u = Url::parse(s).ok()?;
    // A strict round trip rejects credentials, paths, encoded delimiters, URL
    // normalization tricks, explicit default ports and ambiguous IP spellings.
    if u.origin().ascii_serialization() != s || u.port() == Some(0) {
        return None;
    }
    let host = u.host_str()?;
    if matches!(host, "localhost" | "127.0.0.1") {
        return (!production && u.scheme() == "http").then(|| s.to_owned());
    }
    if let Some(sub) = host.strip_suffix(".localhost") {
        return (!production
            && u.scheme() == "http"
            && !sub.contains('.')
            && valid_dns_labels(sub))
        .then(|| s.to_owned());
    }
    if u.scheme() != "https"
        || !host.contains('.')
        || host.parse::<std::net::IpAddr>().is_ok()
        || !valid_dns_labels(host)
    {
        return None;
    }
    Some(s.to_owned())
}

pub fn parse_t3_origin(
    enable_raw: Option<&str>,
    url_raw: Option<&str>,
    allowed: &[String],
    production: bool,
) -> Option<String> {
    let url_trimmed = url_raw.map(str::trim).filter(|s| !s.is_empty());
    let enabled = match enable_raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        None | Some("") => url_trimmed.is_some(),
        Some("1" | "true" | "yes" | "on") => true,
        Some("0" | "false" | "no" | "off") => false,
        Some(_) => panic!("Invalid ENABLE_T3CODE value"),
    };
    if !enabled {
        return None;
    }
    let raw = url_trimmed.expect("T3CODE_PUBLIC_URL is required when T3 Code is enabled");
    let origin = canonical(raw, production).expect("Invalid T3CODE_PUBLIC_URL");
    let host = host_of(&origin);
    let host_no_port = Url::parse(&origin).unwrap().host_str().unwrap().to_owned();
    assert!(
        host_no_port != "healthcheck.railway.app",
        "T3CODE_PUBLIC_URL cannot use healthcheck.railway.app"
    );
    assert!(
        !allowed.iter().any(|o| host_of(o) == host),
        "T3CODE_PUBLIC_URL must use a separate host from Orca origins"
    );
    Some(origin)
}

impl Domains {
    pub fn load(port: u16) -> Self {
        let railway = env::var("RAILWAY_PUBLIC_DOMAIN")
            .ok()
            .map(|h| format!("https://{h}"));
        let prod = env::var_os("RAILWAY_ENVIRONMENT_ID").is_some() || railway.is_some();
        let explicit = env::var("ORCA_PUBLIC_URL").ok();
        let default = explicit
            .or(railway.clone())
            .unwrap_or_else(|| format!("http://localhost:{port}"));
        let extra = env::var("ORCA_ALLOWED_URLS").unwrap_or_default();
        let mut allowed = Vec::new();
        for origin in std::iter::once(default)
            .chain(railway)
            .chain(extra.split(',').filter(|s| !s.is_empty()).map(String::from))
        {
            let origin = canonical(origin.trim(), prod).expect("Invalid public origin");
            if !allowed.contains(&origin) {
                allowed.push(origin);
            }
        }
        let t3_origin = parse_t3_origin(
            env::var("ENABLE_T3CODE").ok().as_deref(),
            env::var("T3CODE_PUBLIC_URL").ok().as_deref(),
            &allowed,
            prod,
        );
        Self::new_with_t3(
            allowed,
            t3_origin,
            PathBuf::from("/data/control/selection.json"),
        )
    }

    #[cfg(test)]
    pub(crate) fn new(allowed: Vec<String>, file: PathBuf) -> Self {
        Self::new_with_t3(allowed, None, file)
    }

    pub(crate) fn new_with_t3(
        allowed: Vec<String>,
        t3_origin: Option<String>,
        file: PathBuf,
    ) -> Self {
        let selected = fs::read(&file)
            .ok()
            .and_then(|v| serde_json::from_slice::<[String; 2]>(&v).ok())
            .filter(|[base, chosen]| base == &allowed[0] && allowed.contains(chosen))
            .map(|[_, chosen]| chosen)
            .unwrap_or_else(|| allowed[0].clone());
        Self {
            allowed,
            t3_origin,
            file,
            selected: RwLock::new(selected),
        }
    }

    pub fn current(&self) -> String {
        self.selected.read().unwrap().clone()
    }

    pub fn set(&self, value: &str) -> io::Result<()> {
        if !self.allowed.iter().any(|s| s == value) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let mut selected = self.selected.write().unwrap();
        let tmp = self.file.with_extension("tmp");
        fs::write(
            &tmp,
            serde_json::to_vec(&[self.allowed[0].as_str(), value])?,
        )?;
        fs::rename(tmp, &self.file)?;
        *selected = value.to_owned();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strict_origins() {
        for bad in [
            "http://test.org",
            "https://test.org?",
            "https://test.org/#x",
            "https://user@test.org",
            "https://test.org:0",
            "https://test.org/..",
            "https://test.org\\",
            "https://test.org/%2e",
            "https://*.test.org",
            "https://test.org.",
            "https://a..org",
            "https://-test.org",
            "http://localhost:9090",
            "https://127.0.0.1",
            "javascript:alert(1)",
        ] {
            assert!(canonical(bad, true).is_none(), "{bad}");
        }
        assert!(canonical("http://127.0.0.1:8080", false).is_some());
        assert_eq!(
            canonical("http://t3.localhost:8080", false).unwrap(),
            "http://t3.localhost:8080"
        );
        assert!(canonical("http://t3.localhost:8080", true).is_none());
        assert!(canonical("https://t3.localhost", true).is_none());
        assert!(canonical("http://a.b.localhost:8080", false).is_none());
        assert_eq!(
            canonical("https://my.test.org/", true).unwrap(),
            "https://my.test.org"
        );
    }
    #[test]
    fn t3_origin_parsing_and_collision_guard() {
        let allowed = vec!["https://orca.test.org".to_owned()];
        assert!(parse_t3_origin(None, None, &allowed, true).is_none());
        assert!(parse_t3_origin(Some("0"), Some("https://t3.test.org"), &allowed, true).is_none());
        assert_eq!(
            parse_t3_origin(None, Some("https://t3.test.org/"), &allowed, true).unwrap(),
            "https://t3.test.org"
        );
        assert_eq!(
            parse_t3_origin(Some("true"), Some("https://t3.test.org"), &allowed, true).unwrap(),
            "https://t3.test.org"
        );
        assert!(
            std::panic::catch_unwind(|| {
                parse_t3_origin(Some("1"), None, &allowed, true);
            })
            .is_err()
        );
        assert!(
            std::panic::catch_unwind(|| {
                parse_t3_origin(Some("1"), Some("https://orca.test.org"), &allowed, true);
            })
            .is_err()
        );
        assert!(
            std::panic::catch_unwind(|| {
                parse_t3_origin(
                    Some("1"),
                    Some("https://healthcheck.railway.app"),
                    &allowed,
                    true,
                );
            })
            .is_err()
        );
    }
    #[test]
    fn persists_only_authorized_choice_for_same_default() {
        let file = env::temp_dir().join(crate::auth::random());
        let init = |a: &str, b: &str| Domains::new(vec![a.into(), b.into()], file.clone());
        let d = init("a", "b");
        assert!(d.set("c").is_err());
        d.set("b").unwrap();
        assert_eq!(init("a", "b").current(), "b");
        assert_eq!(init("a", "c").current(), "a");
        assert_eq!(init("c", "b").current(), "c");
        fs::remove_file(file).unwrap();
    }
}
