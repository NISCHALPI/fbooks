//! Limits on how often something may be done, counted over a sliding window and kept in memory.
//! That assumes one server process, which is how it runs.

use std::{
    collections::{HashMap, VecDeque},
    net::{IpAddr, Ipv6Addr},
    sync::Mutex,
    time::{Duration, Instant},
};

use axum::http::StatusCode;

use crate::{error::ApiError, settings::Settings};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Limit {
    /// Per visitor address: there is no member yet. Generous, because a whole household or
    /// department can share one address.
    SignIn,
    /// The rest are per member.
    Uploads,
    Reports,
    NewTags,
    DetailLookups,
}

impl Limit {
    fn window(self) -> Duration {
        match self {
            Limit::SignIn => Duration::from_secs(600),
            Limit::Uploads | Limit::Reports | Limit::NewTags | Limit::DetailLookups => {
                Duration::from_secs(3600)
            }
        }
    }

    fn allowed(self, settings: &Settings) -> u32 {
        match self {
            Limit::SignIn => settings.max_sign_in_attempts_per_10_minutes,
            Limit::Uploads => settings.max_uploads_per_hour,
            Limit::Reports => settings.max_reports_per_hour,
            Limit::NewTags => settings.max_new_tags_per_hour,
            Limit::DetailLookups => settings.max_detail_lookups_per_hour,
        }
    }
}

/// Past this many keys, the ones with nothing recent are dropped.
const MAX_KEYS: usize = 20_000;

#[derive(Default)]
pub struct RateLimiter {
    hits: Mutex<HashMap<(Limit, String), VecDeque<Instant>>>,
}

impl RateLimiter {
    pub fn check(&self, settings: &Settings, limit: Limit, key: &str) -> Result<(), ApiError> {
        self.check_at(settings, limit, key, Instant::now())
    }

    fn check_at(
        &self,
        settings: &Settings,
        limit: Limit,
        key: &str,
        now: Instant,
    ) -> Result<(), ApiError> {
        let window = limit.window();
        let mut all = self
            .hits
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if all.len() >= MAX_KEYS {
            all.retain(|(limit, _), hits| {
                hits.back()
                    .is_some_and(|&last| now.duration_since(last) < limit.window())
            });
        }
        let hits = all.entry((limit, key.to_owned())).or_default();
        while hits
            .front()
            .is_some_and(|&first| now.duration_since(first) >= window)
        {
            hits.pop_front();
        }
        if hits.len() >= limit.allowed(settings) as usize {
            let wait = hits
                .front()
                .map_or(window, |&first| window - now.duration_since(first));
            let mut error = ApiError::new(StatusCode::TOO_MANY_REQUESTS, "rate_limited");
            error.retry_after_seconds = Some(wait.as_secs_f64().ceil() as u64);
            return Err(error);
        }
        hits.push_back(now);
        Ok(())
    }
}

/// What an address is counted as.
pub fn address_key(address: IpAddr) -> String {
    match address.to_canonical() {
        IpAddr::V4(v4) => v4.to_string(),
        // One subscriber usually controls a whole /64, so single addresses mean nothing.
        IpAddr::V6(v6) => {
            let mut segments = v6.segments();
            segments[4..].fill(0);
            format!("{}/64", Ipv6Addr::from(segments))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> Settings {
        Settings::from_lookup(|name| match name {
            "FBOOKS_MODE" => Some("development".into()),
            "FBOOKS_PUBLIC_URL" => Some("http://localhost".into()),
            "FBOOKS_DATABASE_URL" => Some("postgres://localhost/fbooks".into()),
            "FBOOKS_MAX_REPORTS_PER_HOUR" => Some("2".into()),
            _ => None,
        })
        .unwrap()
    }

    #[test]
    fn the_window_slides() {
        let (limiter, settings, start) = (RateLimiter::default(), settings(), Instant::now());
        let at = |seconds, key| {
            limiter.check_at(
                &settings,
                Limit::Reports,
                key,
                start + Duration::from_secs(seconds),
            )
        };
        assert!(at(0, "a").is_ok());
        assert!(at(100, "a").is_ok());
        assert_eq!(at(200, "a").unwrap_err().retry_after_seconds, Some(3400));
        assert!(at(200, "b").is_ok(), "each key is counted alone");
        assert!(at(3600, "a").is_ok(), "the first one has left the window");
        assert!(at(3601, "a").is_err());
    }

    #[test]
    fn addresses_are_grouped() {
        let key = |text: &str| address_key(text.parse().unwrap());
        assert_eq!(key("192.0.2.7"), "192.0.2.7");
        assert_eq!(key("::ffff:192.0.2.7"), "192.0.2.7");
        assert_eq!(key("2001:db8:1:2:3:4:5:6"), "2001:db8:1:2::/64");
        assert_eq!(key("2001:db8:1:2::1"), "2001:db8:1:2::/64");
    }
}
