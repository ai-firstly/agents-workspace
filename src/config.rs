use std::{env, fs, io, path::PathBuf, sync::RwLock};
use url::Url;

pub struct Domains {
    pub allowed: Vec<String>,
    selected: RwLock<String>,
    file: PathBuf,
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
    if u.scheme() != "https"
        || host.len() > 253
        || !host.contains('.')
        || host.ends_with(".localhost")
        || host.parse::<std::net::IpAddr>().is_ok()
        || !host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    {
        return None;
    }
    Some(s.to_owned())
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
        Self::new(allowed, PathBuf::from("/data/control/selection.json"))
    }

    pub(crate) fn new(allowed: Vec<String>, file: PathBuf) -> Self {
        let selected = fs::read(&file)
            .ok()
            .and_then(|v| serde_json::from_slice::<[String; 2]>(&v).ok())
            .filter(|[base, chosen]| base == &allowed[0] && allowed.contains(chosen))
            .map(|[_, chosen]| chosen)
            .unwrap_or_else(|| allowed[0].clone());
        Self {
            allowed,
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
            canonical("https://my.test.org/", true).unwrap(),
            "https://my.test.org"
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
