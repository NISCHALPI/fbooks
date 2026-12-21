//! Signing in with GitHub or Google: the authorization-code flow with PKCE.

use std::time::Duration;

use anyhow::{Context, bail};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use reqwest::{Client, header};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;
use sha2::{Digest, Sha256};
use url::Url;

use crate::{
    accounts::Identity,
    settings::{OAuthClient, Settings},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    Github,
    Google,
}

impl Provider {
    pub const ALL: [Provider; 2] = [Provider::Github, Provider::Google];

    pub fn name(self) -> &'static str {
        match self {
            Provider::Github => "github",
            Provider::Google => "google",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.name() == name)
    }

    /// The credentials, if this provider is set up.
    pub fn client(self, settings: &Settings) -> Option<&OAuthClient> {
        match self {
            Provider::Github => settings.github.as_ref(),
            Provider::Google => settings.google.as_ref(),
        }
    }

    fn scope(self) -> &'static str {
        match self {
            Provider::Github => "read:user user:email",
            Provider::Google => "openid email profile",
        }
    }

    /// Where the provider sends the browser back to. Must match what is registered with it.
    pub fn redirect_uri(self, settings: &Settings) -> String {
        let site = settings.public_url.origin().ascii_serialization();
        format!("{site}/api/auth/{}/callback", self.name())
    }
}

/// The provider's addresses. Tests put a stand-in here; nothing in the settings can.
#[derive(Clone)]
pub struct Endpoints {
    pub authorize: String,
    pub token: String,
    pub user: String,
    /// GitHub lists addresses separately.
    pub emails: Option<String>,
}

#[derive(Clone)]
pub struct AllEndpoints {
    pub github: Endpoints,
    pub google: Endpoints,
}

impl Default for AllEndpoints {
    fn default() -> Self {
        Self {
            github: Endpoints {
                authorize: "https://github.com/login/oauth/authorize".into(),
                token: "https://github.com/login/oauth/access_token".into(),
                user: "https://api.github.com/user".into(),
                emails: Some("https://api.github.com/user/emails".into()),
            },
            google: Endpoints {
                authorize: "https://accounts.google.com/o/oauth2/v2/auth".into(),
                token: "https://oauth2.googleapis.com/token".into(),
                user: "https://openidconnect.googleapis.com/v1/userinfo".into(),
                emails: None,
            },
        }
    }
}

impl AllEndpoints {
    pub fn of(&self, provider: Provider) -> &Endpoints {
        match provider {
            Provider::Github => &self.github,
            Provider::Google => &self.google,
        }
    }
}

pub fn http_client() -> Client {
    Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(15))
        // GitHub refuses requests without one.
        .user_agent("fbooks")
        .build()
        .expect("an HTTP client with these options can always be built")
}

/// The provider's page to send the browser to.
pub fn authorize_url(
    provider: Provider,
    endpoints: &Endpoints,
    settings: &Settings,
    client: &OAuthClient,
    state: &str,
    verifier: &str,
) -> anyhow::Result<String> {
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let mut url = Url::parse(&endpoints.authorize)?;
    url.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", &client.id)
        .append_pair("redirect_uri", &provider.redirect_uri(settings))
        .append_pair("scope", provider.scope())
        .append_pair("state", state)
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "S256");
    Ok(url.into())
}

/// Trades the code from the callback for who the person is.
pub async fn identity(
    http: &Client,
    provider: Provider,
    endpoints: &Endpoints,
    settings: &Settings,
    client: &OAuthClient,
    code: &str,
    verifier: &str,
) -> anyhow::Result<Identity> {
    #[derive(Deserialize)]
    struct Token {
        access_token: String,
    }
    let redirect_uri = provider.redirect_uri(settings);
    let token: Token = http
        .post(&endpoints.token)
        // GitHub answers in form encoding otherwise.
        .header(header::ACCEPT, "application/json")
        .form(&[
            ("grant_type", "authorization_code"),
            ("client_id", &client.id),
            ("client_secret", &client.secret),
            ("code", code),
            ("redirect_uri", &redirect_uri),
            ("code_verifier", verifier),
        ])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await
        .context("the provider gave no access token")?;

    let user: Value = get(http, &endpoints.user, &token.access_token).await?;
    match provider {
        Provider::Github => {
            let url = endpoints.emails.as_deref().context("no address list")?;
            let emails: Vec<GithubEmail> = get(http, url, &token.access_token).await?;
            github_identity(&user, emails)
        }
        Provider::Google => google_identity(&user),
    }
}

async fn get<T: DeserializeOwned>(http: &Client, url: &str, token: &str) -> anyhow::Result<T> {
    Ok(http
        .get(url)
        .header(header::ACCEPT, "application/json")
        .bearer_auth(token)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?)
}

#[derive(Deserialize)]
struct GithubEmail {
    email: String,
    primary: bool,
    verified: bool,
}

/// The address on the public profile may be anything: only the primary address that GitHub marks
/// verified counts.
fn github_identity(profile: &Value, emails: Vec<GithubEmail>) -> anyhow::Result<Identity> {
    let Some(id) = profile["id"].as_u64() else {
        bail!("GitHub sent no user id");
    };
    let text = |key: &str| profile[key].as_str().filter(|t| !t.is_empty());
    Ok(Identity {
        provider: "github",
        provider_user_id: id.to_string(),
        verified_email: emails
            .into_iter()
            .find(|e| e.primary && e.verified)
            .map(|e| e.email),
        name: text("name").or(text("login")).unwrap_or_default().into(),
        avatar_url: text("avatar_url").map(Into::into),
    })
}

fn google_identity(user: &Value) -> anyhow::Result<Identity> {
    let text = |key: &str| user[key].as_str().filter(|t| !t.is_empty());
    let Some(id) = text("sub") else {
        bail!("Google sent no user id");
    };
    // Exactly `true`: a string or anything else doesn't count.
    let verified = user["email_verified"] == Value::Bool(true);
    Ok(Identity {
        provider: "google",
        provider_user_id: id.into(),
        verified_email: text("email").filter(|_| verified).map(Into::into),
        name: text("name").or(text("email")).unwrap_or_default().into(),
        avatar_url: text("picture").map(Into::into),
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn emails(list: Value) -> Vec<GithubEmail> {
        serde_json::from_value(list).unwrap()
    }

    #[test]
    fn github_trusts_only_the_primary_verified_address() {
        let profile = json!({ "id": 7, "login": "ada", "email": "public@example.com" });
        let found = github_identity(
            &profile,
            emails(json!([
                { "email": "other@example.com", "primary": false, "verified": true },
                { "email": "main@example.com", "primary": true, "verified": true },
            ])),
        )
        .unwrap();
        assert_eq!(found.verified_email.as_deref(), Some("main@example.com"));
        assert_eq!(
            (found.provider_user_id.as_str(), found.name.as_str()),
            ("7", "ada")
        );

        for list in [
            json!([]),
            json!([{ "email": "main@example.com", "primary": true, "verified": false }]),
            json!([{ "email": "other@example.com", "primary": false, "verified": true }]),
        ] {
            let found = github_identity(&profile, emails(list)).unwrap();
            assert_eq!(found.verified_email, None);
        }
    }

    #[test]
    fn google_needs_email_verified_to_be_exactly_true() {
        for (flag, expected) in [
            (json!(true), Some("a@example.com")),
            (json!("true"), None),
            (json!(1), None),
            (json!(false), None),
            (Value::Null, None),
        ] {
            let user = json!({ "sub": "1", "email": "a@example.com", "email_verified": flag });
            let found = google_identity(&user).unwrap();
            assert_eq!(found.verified_email.as_deref(), expected, "{flag}");
        }
        assert!(google_identity(&json!({ "email": "a@example.com" })).is_err());
    }
}
