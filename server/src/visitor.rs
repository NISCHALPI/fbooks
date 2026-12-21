//! Who is really asking. Behind Caddy every connection comes from Caddy, which says in
//! `X-Forwarded-For` who the visitor is. That header is only believed from a trusted proxy.

use std::{
    convert::Infallible,
    net::{IpAddr, SocketAddr},
};

use axum::{
    extract::{ConnectInfo, FromRequestParts},
    http::{HeaderMap, request::Parts},
};
use ipnet::IpNet;

use crate::{app::App, rate_limit::address_key};

/// What to count a visitor as in rate limits.
pub struct Visitor(pub String);

impl FromRequestParts<App> for Visitor {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self, Infallible> {
        let peer = ConnectInfo::<SocketAddr>::from_request_parts(parts, app)
            .await
            .ok()
            .map(|info| info.0.ip());
        Ok(Visitor(match peer {
            Some(peer) => address_key(real_address(
                peer,
                &parts.headers,
                &app.settings.trusted_proxy_addresses,
            )),
            None => "unknown".into(),
        }))
    }
}

/// Reads `X-Forwarded-For` from the right: each trusted proxy vouches for the address before it, and
/// anything further left was written by the visitor and proves nothing.
fn real_address(peer: IpAddr, headers: &HeaderMap, trusted: &[IpNet]) -> IpAddr {
    let is_trusted = |address: IpAddr| {
        trusted
            .iter()
            .any(|net| net.contains(&address.to_canonical()))
    };
    let mut address = peer;
    let forwarded = headers
        .get_all("x-forwarded-for")
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .collect::<Vec<_>>();
    for entry in forwarded.iter().rev() {
        if !is_trusted(address) {
            break;
        }
        match entry.trim().parse() {
            Ok(next) => address = next,
            Err(_) => break,
        }
    }
    address
}

#[cfg(test)]
mod tests {
    use super::*;

    fn real(peer: &str, forwarded: &str) -> String {
        let mut headers = HeaderMap::new();
        headers.insert("x-forwarded-for", forwarded.parse().unwrap());
        let trusted = [
            "127.0.0.0/8".parse().unwrap(),
            "10.0.0.0/8".parse().unwrap(),
        ];
        real_address(peer.parse().unwrap(), &headers, &trusted).to_string()
    }

    #[test]
    fn only_a_trusted_proxy_is_believed() {
        assert_eq!(real("127.0.0.1", "203.0.113.5"), "203.0.113.5");
        assert_eq!(real("198.51.100.9", "203.0.113.5"), "198.51.100.9");
    }

    #[test]
    fn a_visitor_cannot_invent_an_address() {
        // The visitor sent "1.2.3.4"; our proxy appended the address it really saw.
        assert_eq!(real("127.0.0.1", "1.2.3.4, 203.0.113.5"), "203.0.113.5");
        assert_eq!(real("127.0.0.1", "203.0.113.5, 10.0.0.2"), "203.0.113.5");
        assert_eq!(real("127.0.0.1", "nonsense"), "127.0.0.1");
    }
}
