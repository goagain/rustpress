//! Apps that identify themselves with the address of a public document instead
//! of being registered first (OAuth Client ID Metadata Documents).
//!
//! The address comes from a link that anyone can make, so the server only reads
//! small documents from public addresses.

use serde::Deserialize;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;
use url::{Host, Url};

const MAX_BYTES: usize = 64 * 1024;

#[derive(Debug, Deserialize)]
pub struct ClientDocument {
    client_id: String,
    pub client_name: String,
    pub redirect_uris: Vec<String>,
}

/// Whether a client ID is an address and not the ID of a registered app
pub fn is_document_url(client_id: &str) -> bool {
    client_id.starts_with("https://")
}

fn check_url(client_id: &str) -> Option<(Url, String)> {
    let url = Url::parse(client_id).ok()?;
    let Some(Host::Domain(host)) = url.host() else {
        return None;
    };
    let host = host.to_string();
    let valid = url.scheme() == "https"
        && url.port().is_none()
        && url.path() != "/"
        && url.fragment().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        // Other spellings of the same address would look like different apps
        && url.as_str() == client_id;
    valid.then_some((url, host))
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_documentation()
        || a == 0
        || a >= 224
        || (a == 100 && (64..128).contains(&b))
        || (a == 192 && b == 0 && c == 0)
        || (a == 198 && (b == 18 || b == 19)))
}

fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => is_public_v4(ip),
        IpAddr::V6(ip) => {
            let [a, b, ..] = ip.segments();
            match ip.to_ipv4_mapped() {
                Some(ip) => is_public_v4(ip),
                // Global addresses, without those that contain an IPv4 address or
                // are reserved for documentation
                None => {
                    a & 0xe000 == 0x2000
                        && a != 0x2002
                        && !(a == 0x2001 && (b < 0x0200 || b == 0x0db8))
                }
            }
        }
    }
}

/// A client that connects only to the public addresses of a host, so that the
/// host cannot point to a server in the internal network
pub async fn public_client(host: &str) -> Result<reqwest::Client, String> {
    let addresses: Vec<SocketAddr> = tokio::net::lookup_host((host, 443))
        .await
        .map_err(|e| e.to_string())?
        .collect();
    if addresses.is_empty() || !addresses.iter().all(|a| is_public(a.ip())) {
        return Err("not a public address".to_string());
    }
    // Connect to exactly the addresses that were checked
    reqwest::Client::builder()
        .user_agent(concat!("RustPress/", env!("CARGO_PKG_VERSION")))
        .resolve_to_addrs(host, &addresses)
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| e.to_string())
}

/// Read the document of an app
pub async fn fetch(client_id: &str) -> Result<ClientDocument, String> {
    let (url, host) =
        check_url(client_id).ok_or("The address that identifies this app is not valid")?;
    let unreachable = |e: &dyn std::fmt::Display| {
        tracing::warn!("Could not read the client document {client_id:?}: {e}");
        format!("The information about this app could not be read from {host}")
    };

    let mut response = public_client(&host)
        .await
        .map_err(|e| unreachable(&e))?
        .get(url)
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|e| unreachable(&e))?;
    if response.status() != reqwest::StatusCode::OK {
        return Err(unreachable(&response.status()));
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| unreachable(&e))? {
        body.extend_from_slice(&chunk);
        if body.len() > MAX_BYTES {
            return Err(unreachable(&"too large"));
        }
    }
    let document: ClientDocument = serde_json::from_slice(&body).map_err(|e| unreachable(&e))?;
    if document.client_id != client_id {
        return Err(format!("The information at {host} belongs to another app"));
    }
    Ok(document)
}

/// The site that vouches for an app with a document
pub fn publisher(client_id: &str) -> Option<String> {
    is_document_url(client_id)
        .then(|| check_url(client_id))
        .flatten()
        .map(|(_, host)| host)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn document_addresses() {
        let good = "https://claude.ai/oauth/claude-code-client-metadata";
        assert_eq!(publisher(good).as_deref(), Some("claude.ai"));
        for bad in [
            "http://app.example/client.json",
            "https://app.example/",
            "https://app.example",
            "https://app.example:8443/client.json",
            "https://127.0.0.1/client.json",
            "https://[::1]/client.json",
            "https://2130706433/client.json",
            "https://user@app.example/client.json",
            "https://app.example/client.json#x",
            "https://app.example/a/../client.json",
            "https://APP.example/client.json",
        ] {
            assert!(check_url(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn only_public_addresses() {
        for good in ["1.1.1.1", "160.79.104.10", "2606:4700::1111"] {
            assert!(is_public(good.parse().unwrap()), "{good}");
        }
        for bad in [
            "0.0.0.0",
            "10.0.0.1",
            "100.64.0.1",
            "127.0.0.1",
            "169.254.169.254",
            "172.16.0.1",
            "192.168.1.1",
            "198.18.0.1",
            "224.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "::ffff:192.168.1.1",
            "64:ff9b::c0a8:101",
            "2002:c0a8:101::",
            "fc00::1",
            "fe80::1",
        ] {
            assert!(!is_public(bad.parse().unwrap()), "{bad}");
        }
    }
}
