//! Requests that plugins send to other servers

use super::error;
use crate::auth::client_document::public_client;
use crate::plugin::PluginHostState;
use crate::plugin::rustpress::plugin::http::{Host, HostRequest, HostResponse};
use crate::plugin::rustpress::plugin::types::Error;
use crate::plugin::settings::PluginSettings;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use std::collections::HashSet;
use std::time::Duration;
use url::Url;
use wasmtime::Result;
use wasmtime::component::Resource;

const PREFIX: &str = "http:";
/// Allows the servers that the administrator entered in the settings
const SETTINGS: &str = "http:settings";
const MAX_HEADERS: usize = 50;
const MAX_TEXT_BYTES: usize = 8192;
const MAX_BODY_BYTES: usize = 1024 * 1024;

pub struct HttpRequest {
    method: String,
    url: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

pub struct HttpResponse {
    status: u16,
    headers: HeaderMap,
    body: Vec<u8>,
}

/// Check the host in permissions such as "http:api.example.com"
pub fn check_permission(permission: &str) -> std::result::Result<(), String> {
    let Some(host) = permission.strip_prefix(PREFIX) else {
        return Ok(());
    };
    let is_domain = host.contains('.')
        && !host.contains('*')
        && Url::parse(&format!("https://{host}/"))
            .is_ok_and(|url| url.domain() == Some(host) && url.port().is_none());
    if permission == SETTINGS || is_domain {
        Ok(())
    } else {
        Err(format!(
            "The permission {permission:?} must contain a host, such as \"http:api.example.com\""
        ))
    }
}

/// Whether a plugin may use an address, and whether the administrator chose its
/// server. Those can be in the internal network.
fn access(url: &Url, permissions: &HashSet<String>, settings: &PluginSettings) -> Option<bool> {
    if !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    if permissions.contains(SETTINGS) && settings.allows(url) {
        return Some(true);
    }
    let host = url.domain()?;
    (url.scheme() == "https"
        && url.port().is_none()
        && permissions.contains(&format!("{PREFIX}{host}")))
    .then_some(false)
}

/// Whether a plugin may send requests or the browser to an address
pub fn is_allowed(url: &Url, permissions: &HashSet<String>, settings: &PluginSettings) -> bool {
    access(url, permissions, settings).is_some()
}

async fn send(
    request: &HttpRequest,
    permissions: &HashSet<String>,
    settings: &PluginSettings,
) -> std::result::Result<HttpResponse, Error> {
    let invalid = |message: &str| error("invalid-argument", message);
    let failed = |message: String| error("failed", message);

    let url = Url::parse(&request.url).map_err(|_| invalid("The address is not valid"))?;
    let host = url.host_str().unwrap_or_default().to_string();
    let chosen_by_admin = access(&url, permissions, settings).ok_or_else(|| {
        error(
            "permission-denied",
            format!(
                "The plugin may not send requests to {}",
                url.origin().ascii_serialization()
            ),
        )
    })?;
    let method = match request.method.as_str() {
        "GET" => reqwest::Method::GET,
        "HEAD" => reqwest::Method::HEAD,
        "POST" => reqwest::Method::POST,
        "PUT" => reqwest::Method::PUT,
        "PATCH" => reqwest::Method::PATCH,
        "DELETE" => reqwest::Method::DELETE,
        _ => return Err(invalid("The method is not supported")),
    };
    let mut headers = HeaderMap::new();
    for (name, value) in &request.headers {
        let name = HeaderName::from_bytes(name.as_bytes())
            .map_err(|_| invalid("A header name is not valid"))?;
        // These belong to the connection
        if matches!(
            name.as_str(),
            "host" | "content-length" | "connection" | "transfer-encoding" | "upgrade" | "te"
        ) {
            return Err(invalid("This header cannot be set"));
        }
        let value =
            HeaderValue::from_str(value).map_err(|_| invalid("A header value is not valid"))?;
        headers.insert(name, value);
    }

    let client = if chosen_by_admin {
        reqwest::Client::builder()
            .user_agent(concat!("RustPress/", env!("CARGO_PKG_VERSION")))
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| e.to_string())
    } else {
        public_client(&host).await
    };
    let client = client.map_err(|e| failed(format!("Could not connect to {host}: {e}")))?;
    // The address can contain secrets, so it must not be in errors
    let mut response = client
        .request(method, url)
        .headers(headers)
        .body(request.body.clone())
        .send()
        .await
        .map_err(|e| failed(format!("Could not connect to {host}: {}", e.without_url())))?;
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| failed(e.without_url().to_string()))?
    {
        body.extend_from_slice(&chunk);
        if body.len() > MAX_BODY_BYTES {
            return Err(failed("The response is too large".to_string()));
        }
    }
    Ok(HttpResponse {
        status: response.status().as_u16(),
        headers: response.headers().clone(),
        body,
    })
}

impl Host for PluginHostState {}

impl HostRequest for PluginHostState {
    async fn new(&mut self, method: String, url: String) -> Result<Resource<HttpRequest>> {
        wasmtime::ensure!(url.len() <= MAX_TEXT_BYTES, "the address is too long");
        Ok(self.table.push(HttpRequest {
            method,
            url,
            headers: Vec::new(),
            body: Vec::new(),
        })?)
    }

    async fn set_header(
        &mut self,
        this: Resource<HttpRequest>,
        name: String,
        value: String,
    ) -> Result<()> {
        wasmtime::ensure!(
            name.len() <= MAX_TEXT_BYTES && value.len() <= MAX_TEXT_BYTES,
            "the header is too long"
        );
        let headers = &mut self.table.get_mut(&this)?.headers;
        headers.retain(|(other, _)| !other.eq_ignore_ascii_case(&name));
        wasmtime::ensure!(headers.len() < MAX_HEADERS, "too many headers");
        headers.push((name, value));
        Ok(())
    }

    async fn set_body(&mut self, this: Resource<HttpRequest>, body: Vec<u8>) -> Result<()> {
        wasmtime::ensure!(body.len() <= MAX_BODY_BYTES, "the body is too large");
        self.table.get_mut(&this)?.body = body;
        Ok(())
    }

    async fn send(
        &mut self,
        this: Resource<HttpRequest>,
    ) -> Result<std::result::Result<Resource<HttpResponse>, Error>> {
        let request = self.table.get(&this)?;
        match send(request, &self.granted_permissions, &self.settings).await {
            Ok(response) => Ok(Ok(self.table.push(response)?)),
            Err(e) => Ok(Err(e)),
        }
    }

    async fn drop(&mut self, this: Resource<HttpRequest>) -> Result<()> {
        self.table.delete(this)?;
        Ok(())
    }
}

impl HostResponse for PluginHostState {
    async fn status(&mut self, this: Resource<HttpResponse>) -> Result<u16> {
        Ok(self.table.get(&this)?.status)
    }

    async fn header(
        &mut self,
        this: Resource<HttpResponse>,
        name: String,
    ) -> Result<Option<String>> {
        let value = self.table.get(&this)?.headers.get(name);
        Ok(value.map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned()))
    }

    async fn body(&mut self, this: Resource<HttpResponse>) -> Result<Vec<u8>> {
        Ok(self.table.get(&this)?.body.clone())
    }

    async fn drop(&mut self, this: Resource<HttpResponse>) -> Result<()> {
        self.table.delete(this)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permissions_name_one_host() {
        for good in ["post:write", "http:settings", "http:api.example.com"] {
            assert!(check_permission(good).is_ok(), "{good}");
        }
        for bad in [
            "http:",
            "http:*",
            "http:*.example.com",
            "http:localhost",
            "http:127.0.0.1",
            "http:Example.com",
            "http:example.com:8443",
            "http:example.com/path",
            "http:a@example.com",
            "http:https://example.com",
        ] {
            assert!(check_permission(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn only_permitted_addresses() {
        let definitions: Vec<_> = serde_json::from_value(serde_json::json!([
            { "name": "server", "label": "Server", "type": "url" },
        ]))
        .unwrap();
        let stored = serde_json::json!({ "server": "http://10.0.0.1:8080" });
        let settings = PluginSettings::new(&definitions, Some(&stored));
        let check = |permission: &str, url: &str| {
            let permissions = HashSet::from([permission.to_string()]);
            access(&Url::parse(url).unwrap(), &permissions, &settings)
        };
        let api = "http:api.example.com";
        assert_eq!(check(api, "https://api.example.com/a?b"), Some(false));
        for other in [
            "http://api.example.com/",
            "https://api.example.com:8443/",
            "https://example.com/",
            "https://a.api.example.com/",
            "https://api.example.com.evil.example/",
            "https://user@api.example.com/",
            "http://10.0.0.1:8080/",
        ] {
            assert_eq!(check(api, other), None, "{other}");
        }
        assert_eq!(check(SETTINGS, "http://10.0.0.1:8080/a"), Some(true));
        assert_eq!(check(SETTINGS, "https://api.example.com/"), None);
        assert_eq!(check("post:write", "http://10.0.0.1:8080/a"), None);
    }
}
