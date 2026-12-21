//! Settings come from `FBOOKS_*` environment variables. The server refuses to start when one that
//! it needs is missing or unsafe, and says which.

use std::{net::IpAddr, path::PathBuf};

use anyhow::{Context, bail};
use ipnet::IpNet;
use url::Url;

const DEVELOPMENT_COOKIE_SECRET: &str = "development-only-not-a-secret-at-all";
const MIN_COOKIE_SECRET_LENGTH: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Production,
    Development,
}

#[derive(Clone)]
pub struct OAuthClient {
    pub id: String,
    pub secret: String,
}

#[derive(Clone)]
pub struct Settings {
    pub mode: Mode,
    pub public_url: Url,
    /// Lowercased.
    pub owner_emails: Vec<String>,
    pub github: Option<OAuthClient>,
    pub google: Option<OAuthClient>,
    pub sign_in_cookie_secret: String,
    pub database_url: String,
    pub file_storage_dir: PathBuf,
    /// Extra addresses the cross-site check accepts, as origins.
    pub dev_frontend_origins: Vec<String>,
    pub allow_test_sign_in: bool,
    pub max_upload_file_mb: u64,
    pub min_free_disk_mb: u64,
    pub stay_signed_in_days: u32,
    pub invite_valid_days: u32,
    pub max_sign_in_attempts_per_10_minutes: u32,
    pub max_uploads_per_hour: u32,
    pub max_reports_per_hour: u32,
    pub max_new_tags_per_hour: u32,
    pub max_detail_lookups_per_hour: u32,
    pub trusted_proxy_addresses: Vec<IpNet>,
}

impl Settings {
    pub fn from_env() -> anyhow::Result<Self> {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    /// `lookup` gives the value of a variable. An empty value counts as not set, because Compose
    /// passes on `${NAME:-}` as an empty string.
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> anyhow::Result<Self> {
        let get = |name: &str| {
            lookup(name)
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
        };

        let mode = match get("FBOOKS_MODE").as_deref() {
            None | Some("production") => Mode::Production,
            Some("development") => Mode::Development,
            Some(other) => bail!("FBOOKS_MODE must be production or development, not {other:?}"),
        };
        let production = mode == Mode::Production;

        let public_url = get("FBOOKS_PUBLIC_URL")
            .context("FBOOKS_PUBLIC_URL is required: the address people open")?;
        let public_url = Url::parse(&public_url)
            .with_context(|| format!("FBOOKS_PUBLIC_URL is not an address: {public_url:?}"))?;
        if !matches!(public_url.scheme(), "http" | "https") || public_url.host_str().is_none() {
            bail!("FBOOKS_PUBLIC_URL must be a http:// or https:// address");
        }
        if public_url.path() != "/" || public_url.query().is_some() {
            bail!("FBOOKS_PUBLIC_URL must have no path: fbooks runs at the top of its address");
        }
        if production && public_url.scheme() != "https" && !is_this_computer(&public_url) {
            bail!("FBOOKS_PUBLIC_URL must use https, except for localhost");
        }

        let owner_emails: Vec<String> = list(get("FBOOKS_OWNER_EMAILS"))
            .map(|email| email.to_lowercase())
            .collect();
        if let Some(bad) = owner_emails.iter().find(|email| !email.contains('@')) {
            bail!("FBOOKS_OWNER_EMAILS has something that is not an email address: {bad:?}");
        }
        if production && owner_emails.is_empty() {
            bail!("FBOOKS_OWNER_EMAILS is required: the email address of whoever owns this server");
        }

        let oauth = |provider: &str| -> anyhow::Result<Option<OAuthClient>> {
            let id_name = format!("FBOOKS_{provider}_OAUTH_CLIENT_ID");
            let secret_name = format!("FBOOKS_{provider}_OAUTH_CLIENT_SECRET");
            match (get(&id_name), get(&secret_name)) {
                (Some(id), Some(secret)) => Ok(Some(OAuthClient { id, secret })),
                (None, None) => Ok(None),
                _ => bail!("{id_name} and {secret_name} must be set together"),
            }
        };
        let github = oauth("GITHUB")?;
        let google = oauth("GOOGLE")?;
        if production && github.is_none() && google.is_none() {
            bail!(
                "Nobody could sign in: set FBOOKS_GITHUB_OAUTH_CLIENT_ID and \
                 FBOOKS_GITHUB_OAUTH_CLIENT_SECRET, or the two FBOOKS_GOOGLE_OAUTH_CLIENT_* ones"
            );
        }

        let sign_in_cookie_secret = match get("FBOOKS_SIGN_IN_COOKIE_SECRET") {
            Some(secret) => secret,
            None if production => bail!("FBOOKS_SIGN_IN_COOKIE_SECRET is required"),
            None => DEVELOPMENT_COOKIE_SECRET.to_owned(),
        };
        // The length is needed in any mode: the cookie key is derived from it.
        if sign_in_cookie_secret.len() < MIN_COOKIE_SECRET_LENGTH
            || (production && sign_in_cookie_secret == DEVELOPMENT_COOKIE_SECRET)
        {
            bail!(
                "FBOOKS_SIGN_IN_COOKIE_SECRET must be a random text of at least \
                 {MIN_COOKIE_SECRET_LENGTH} characters"
            );
        }

        let allow_test_sign_in = match get("FBOOKS_ALLOW_TEST_SIGN_IN").as_deref() {
            None | Some("false") => false,
            Some("true") => true,
            Some(other) => bail!("FBOOKS_ALLOW_TEST_SIGN_IN must be true or false, not {other:?}"),
        };
        if production && allow_test_sign_in {
            bail!("FBOOKS_ALLOW_TEST_SIGN_IN is refused in production: anyone could sign in");
        }

        let database_url = get("FBOOKS_DATABASE_URL").context("FBOOKS_DATABASE_URL is required")?;

        let file_storage_dir = match get("FBOOKS_FILE_STORAGE_DIR") {
            Some(dir) => PathBuf::from(dir),
            None if production => bail!("FBOOKS_FILE_STORAGE_DIR is required"),
            None => PathBuf::from("data"),
        };

        let dev_frontend_origins = list(get("FBOOKS_DEV_FRONTEND_URLS"))
            .map(|address| {
                Url::parse(&address)
                    .map(|url| url.origin().ascii_serialization())
                    .with_context(|| {
                        format!("FBOOKS_DEV_FRONTEND_URLS: not an address: {address:?}")
                    })
            })
            .collect::<anyhow::Result<Vec<_>>>()?;
        if production && !dev_frontend_origins.is_empty() {
            bail!("FBOOKS_DEV_FRONTEND_URLS is only for development");
        }

        let number = |name: &str, default: u32| -> anyhow::Result<u32> {
            match get(name) {
                None => Ok(default),
                Some(text) => text
                    .parse::<u32>()
                    .ok()
                    .filter(|&n| n > 0)
                    .with_context(|| {
                        format!("{name} must be a whole number above 0, not {text:?}")
                    }),
            }
        };

        let trusted_proxy_addresses = match get("FBOOKS_TRUSTED_PROXY_ADDRESSES") {
            None => vec![parse_net("127.0.0.0/8")?, parse_net("::1")?],
            some => list(some)
                .map(|address| parse_net(&address))
                .collect::<anyhow::Result<_>>()?,
        };

        Ok(Self {
            mode,
            public_url,
            owner_emails,
            github,
            google,
            sign_in_cookie_secret,
            database_url,
            file_storage_dir,
            dev_frontend_origins,
            allow_test_sign_in,
            max_upload_file_mb: number("FBOOKS_MAX_UPLOAD_FILE_MB", 100)?.into(),
            min_free_disk_mb: number("FBOOKS_MIN_FREE_DISK_MB", 2048)?.into(),
            stay_signed_in_days: number("FBOOKS_STAY_SIGNED_IN_DAYS", 30)?,
            invite_valid_days: number("FBOOKS_INVITE_VALID_DAYS", 7)?,
            max_sign_in_attempts_per_10_minutes: number(
                "FBOOKS_MAX_SIGN_IN_ATTEMPTS_PER_10_MINUTES",
                120,
            )?,
            max_uploads_per_hour: number("FBOOKS_MAX_UPLOADS_PER_HOUR", 120)?,
            max_reports_per_hour: number("FBOOKS_MAX_REPORTS_PER_HOUR", 20)?,
            max_new_tags_per_hour: number("FBOOKS_MAX_NEW_TAGS_PER_HOUR", 300)?,
            max_detail_lookups_per_hour: number("FBOOKS_MAX_DETAIL_LOOKUPS_PER_HOUR", 60)?,
            trusted_proxy_addresses,
        })
    }

    pub fn is_production(&self) -> bool {
        self.mode == Mode::Production
    }

    /// Whether cookies are marked `Secure`. It follows the public address, not the mode: local
    /// mode runs as production over plain http, where some browsers drop a `Secure` cookie.
    pub fn secure_cookies(&self) -> bool {
        self.public_url.scheme() == "https"
    }

    /// Whether a browser on this origin may make changes.
    pub fn allows_origin(&self, origin: &str) -> bool {
        origin == self.public_url.origin().ascii_serialization()
            || self
                .dev_frontend_origins
                .iter()
                .any(|allowed| allowed == origin)
    }

    pub fn is_owner_email(&self, email: &str) -> bool {
        self.owner_emails
            .iter()
            .any(|owner| owner.eq_ignore_ascii_case(email))
    }
}

fn list(value: Option<String>) -> impl Iterator<Item = String> {
    value
        .unwrap_or_default()
        .split(',')
        .map(|item| item.trim().to_owned())
        .filter(|item| !item.is_empty())
        .collect::<Vec<_>>()
        .into_iter()
}

/// An address range such as `10.0.0.0/8`, or one address.
fn parse_net(text: &str) -> anyhow::Result<IpNet> {
    text.parse::<IpNet>()
        .or_else(|_| text.parse::<IpAddr>().map(IpNet::from))
        .with_context(|| format!("FBOOKS_TRUSTED_PROXY_ADDRESSES: not an address: {text:?}"))
}

fn is_this_computer(url: &Url) -> bool {
    matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    const PRODUCTION: &[(&str, &str)] = &[
        ("FBOOKS_PUBLIC_URL", "https://fbooks.example.ts.net"),
        (
            "FBOOKS_OWNER_EMAILS",
            "Owner@Example.com, second@example.com",
        ),
        ("FBOOKS_GITHUB_OAUTH_CLIENT_ID", "id"),
        ("FBOOKS_GITHUB_OAUTH_CLIENT_SECRET", "secret"),
        (
            "FBOOKS_SIGN_IN_COOKIE_SECRET",
            "0123456789012345678901234567890123456789",
        ),
        ("FBOOKS_DATABASE_URL", "postgres://db/fbooks"),
        ("FBOOKS_FILE_STORAGE_DIR", "/data"),
    ];

    /// The production settings with some replaced; an empty value removes one.
    fn load(changes: &[(&str, &str)]) -> anyhow::Result<Settings> {
        let mut vars: HashMap<&str, &str> = PRODUCTION.iter().copied().collect();
        vars.extend(changes.iter().copied());
        Settings::from_lookup(|name| vars.get(name).map(|v| v.to_string()))
    }

    fn refusal(changes: &[(&str, &str)]) -> String {
        match load(changes) {
            Ok(_) => panic!("should have refused to start with {changes:?}"),
            Err(error) => format!("{error:#}"),
        }
    }

    #[test]
    fn a_complete_production_setup_is_accepted() {
        let settings = load(&[]).unwrap();
        assert_eq!(settings.mode, Mode::Production);
        assert_eq!(
            settings.owner_emails,
            ["owner@example.com", "second@example.com"]
        );
        assert!(settings.is_owner_email("OWNER@example.com"));
        assert!(settings.allows_origin("https://fbooks.example.ts.net"));
        assert!(!settings.allows_origin("https://evil.example"));
        assert!(!settings.allow_test_sign_in);
        assert_eq!(settings.max_upload_file_mb, 100);
    }

    #[test]
    fn local_mode_may_use_http() {
        let settings = load(&[("FBOOKS_PUBLIC_URL", "http://localhost:8080")]).unwrap();
        assert!(settings.allows_origin("http://localhost:8080"));
        assert!(!settings.secure_cookies());
        assert!(load(&[]).unwrap().secure_cookies());
    }

    #[test]
    fn missing_settings_are_refused_by_name() {
        for name in [
            "FBOOKS_PUBLIC_URL",
            "FBOOKS_OWNER_EMAILS",
            "FBOOKS_SIGN_IN_COOKIE_SECRET",
            "FBOOKS_DATABASE_URL",
            "FBOOKS_FILE_STORAGE_DIR",
        ] {
            assert!(refusal(&[(name, "")]).contains(name), "{name}");
        }
    }

    #[test]
    fn production_refuses_to_start_without_a_way_to_sign_in() {
        let message = refusal(&[
            ("FBOOKS_GITHUB_OAUTH_CLIENT_ID", ""),
            ("FBOOKS_GITHUB_OAUTH_CLIENT_SECRET", ""),
        ]);
        assert!(message.contains("Nobody could sign in"), "{message}");
    }

    #[test]
    fn half_an_oauth_client_is_refused() {
        assert!(refusal(&[("FBOOKS_GITHUB_OAUTH_CLIENT_SECRET", "")]).contains("together"));
        assert!(refusal(&[("FBOOKS_GOOGLE_OAUTH_CLIENT_ID", "id")]).contains("together"));
    }

    #[test]
    fn production_refuses_test_sign_in() {
        assert!(refusal(&[("FBOOKS_ALLOW_TEST_SIGN_IN", "true")]).contains("TEST_SIGN_IN"));
    }

    #[test]
    fn production_refuses_weak_secrets_and_plain_http() {
        refusal(&[("FBOOKS_SIGN_IN_COOKIE_SECRET", "short")]);
        refusal(&[("FBOOKS_SIGN_IN_COOKIE_SECRET", DEVELOPMENT_COOKIE_SECRET)]);
        refusal(&[("FBOOKS_PUBLIC_URL", "http://fbooks.example.ts.net")]);
        refusal(&[("FBOOKS_PUBLIC_URL", "https://example.com/books")]);
        refusal(&[("FBOOKS_DEV_FRONTEND_URLS", "http://localhost:5173")]);
    }

    #[test]
    fn mistakes_are_refused_not_ignored() {
        refusal(&[("FBOOKS_MODE", "prod")]);
        refusal(&[("FBOOKS_ALLOW_TEST_SIGN_IN", "yes")]);
        refusal(&[("FBOOKS_MAX_UPLOAD_FILE_MB", "100MB")]);
        refusal(&[("FBOOKS_STAY_SIGNED_IN_DAYS", "0")]);
        refusal(&[("FBOOKS_TRUSTED_PROXY_ADDRESSES", "caddy")]);
        refusal(&[("FBOOKS_OWNER_EMAILS", "owner")]);
    }

    #[test]
    fn development_needs_little() {
        let settings = Settings::from_lookup(|name| match name {
            "FBOOKS_MODE" => Some("development".into()),
            "FBOOKS_PUBLIC_URL" => Some("http://localhost:5173".into()),
            "FBOOKS_DATABASE_URL" => Some("postgres://localhost/fbooks".into()),
            _ => None,
        })
        .unwrap();
        assert!(!settings.is_production());
        assert_eq!(settings.trusted_proxy_addresses.len(), 2);
    }
}
