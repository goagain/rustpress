//! Catalog of plugins and themes that can be installed from the admin panel
//!
//! The catalog is a static JSON file, built from a GitHub repository where
//! every package is reviewed. It is the trust anchor: it names the exact file
//! to download and its SHA-256, so neither the author nor the download server
//! can replace a package after it was reviewed. The catalog is built in
//! https://github.com/rustpress/marketplace.

use crate::dto::plugin::PluginManifest;
use reqwest::Url;
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

const DEFAULT_URL: &str =
    "https://raw.githubusercontent.com/rustpress/marketplace/index/v1/index.json";
const MAX_INDEX_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_PACKAGE_BYTES: usize = 32 * 1024 * 1024;
const CACHE_TIME: Duration = Duration::from_secs(5 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Plugin,
    Theme,
}

impl Kind {
    fn check_api(self, api: &str) -> Result<(), String> {
        match self {
            Kind::Plugin => crate::plugin::check_api("plugin", api, crate::plugin::API_VERSION),
            Kind::Theme => crate::plugin::check_api("theme", api, crate::theme::API_VERSION),
        }
    }
}

/// Entries the server cannot read are skipped, so that the catalog can grow
#[derive(Deserialize)]
struct Index {
    packages: Vec<serde_json::Value>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Package {
    pub kind: Kind,
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub author: String,
    pub homepage: Url,
    pub versions: Vec<Release>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Release {
    pub version: Version,
    /// Plugin or theme API it was made for
    pub api: String,
    #[serde(default)]
    pub permissions: Vec<String>,
    #[serde(default)]
    pub optional_permissions: Vec<String>,
    pub url: Url,
    pub sha256: String,
    pub size: u64,
    /// Why this version must not be used, if it was withdrawn
    #[serde(default)]
    pub withdrawn: Option<String>,
}

/// A package as shown to the administrator
#[derive(Debug, Serialize)]
pub struct Listing {
    kind: Kind,
    id: String,
    name: String,
    description: String,
    author: String,
    homepage: Url,
    /// Newest version this server can run, else the newest one
    version: Version,
    size: u64,
    permissions: Vec<String>,
    optional_permissions: Vec<String>,
    installed: Option<String>,
    /// `install`, `update` or nothing
    action: Option<&'static str>,
    /// Something the administrator should know
    problem: Option<String>,
}

impl Package {
    fn newest(&self, accept: impl Fn(&Release) -> bool) -> Option<&Release> {
        self.versions
            .iter()
            .filter(|r| r.withdrawn.is_none() && accept(r))
            .max_by(|a, b| a.version.cmp(&b.version))
    }

    /// Find a version and check that it may be installed
    pub fn release(&self, version: &str) -> Result<&Release, String> {
        let release = self
            .versions
            .iter()
            .find(|r| r.version.to_string() == version)
            .ok_or_else(|| format!("{} has no version {version}", self.name))?;
        if let Some(reason) = &release.withdrawn {
            return Err(format!("Version {version} was withdrawn: {reason}"));
        }
        self.kind.check_api(&release.api)?;
        Ok(release)
    }

    /// `None` if there is nothing to show: not installed and nothing to install
    pub fn listing(&self, installed: Option<&str>) -> Option<Listing> {
        let usable = self.newest(|r| self.kind.check_api(&r.api).is_ok());
        let current =
            installed.and_then(|v| self.versions.iter().find(|r| r.version.to_string() == v));
        let shown = usable.or_else(|| self.newest(|_| true)).or(current)?;

        let action = match (usable, installed) {
            (Some(_), None) => Some("install"),
            (Some(new), Some(old)) if Version::parse(old).is_ok_and(|old| new.version > old) => {
                Some("update")
            }
            _ => None,
        };
        let withdrawn = current
            .and_then(|r| r.withdrawn.as_ref())
            .map(|reason| format!("The installed version was withdrawn: {reason}"));
        Some(Listing {
            kind: self.kind,
            id: self.id.clone(),
            name: self.name.clone(),
            description: self.description.clone(),
            author: self.author.clone(),
            homepage: self.homepage.clone(),
            version: shown.version.clone(),
            size: shown.size,
            permissions: shown.permissions.clone(),
            optional_permissions: shown.optional_permissions.clone(),
            installed: installed.map(str::to_string),
            action,
            problem: withdrawn.or_else(|| match (usable, installed) {
                (None, None) => self.kind.check_api(&shown.api).err(),
                _ => None,
            }),
        })
    }
}

impl Release {
    /// The administrator approved what the catalog says, so the package must
    /// not ask for anything else.
    pub fn check_manifest(&self, id: &str, manifest: &PluginManifest) -> Result<(), String> {
        let same = |a: &[String], b: &[String]| {
            a.iter().all(|p| b.contains(p)) && b.iter().all(|p| a.contains(p))
        };
        if manifest.package.id == id
            && manifest.package.version == self.version.to_string()
            && same(&manifest.permissions.required, &self.permissions)
            && same(&manifest.permissions.optional, &self.optional_permissions)
        {
            Ok(())
        } else {
            Err("The package does not match its marketplace entry".to_string())
        }
    }
}

pub struct Marketplace {
    index_url: Url,
    client: reqwest::Client,
    cache: Mutex<Option<(Instant, Arc<Vec<Package>>)>>,
}

impl Marketplace {
    pub fn from_env() -> Self {
        let url = std::env::var("MARKETPLACE_URL")
            .ok()
            .filter(|u| !u.is_empty());
        Self::new(url.as_deref().unwrap_or(DEFAULT_URL)).expect("MARKETPLACE_URL is invalid")
    }

    fn new(index_url: &str) -> anyhow::Result<Self> {
        let index_url = Url::parse(index_url)?;
        let index = index_url.clone();
        let redirects = reqwest::redirect::Policy::custom(move |attempt| {
            if attempt.previous().len() > 5 {
                attempt.error("too many redirects")
            } else if !allowed(&index, attempt.url()) {
                attempt.error("redirect to an unencrypted address")
            } else {
                attempt.follow()
            }
        });
        let client = reqwest::Client::builder()
            .user_agent(concat!("RustPress/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(90))
            .redirect(redirects)
            .build()?;
        Ok(Self {
            index_url,
            client,
            cache: Mutex::default(),
        })
    }

    pub async fn packages(&self) -> anyhow::Result<Arc<Vec<Package>>> {
        let mut cache = self.cache.lock().await;
        if let Some((time, packages)) = &*cache
            && time.elapsed() < CACHE_TIME
        {
            return Ok(packages.clone());
        }
        let data = self.fetch(&self.index_url, MAX_INDEX_BYTES).await?;
        let packages = Arc::new(parse_index(&data)?);
        *cache = Some((Instant::now(), packages.clone()));
        Ok(packages)
    }

    pub async fn find(&self, kind: Kind, id: &str) -> anyhow::Result<Option<Package>> {
        let packages = self.packages().await?;
        Ok(packages
            .iter()
            .find(|p| p.kind == kind && p.id == id)
            .cloned())
    }

    /// Download a package and check that it is the reviewed file
    pub async fn download(&self, release: &Release) -> anyhow::Result<Vec<u8>> {
        let data = self.fetch(&release.url, MAX_PACKAGE_BYTES).await?;
        anyhow::ensure!(
            format!("{:x}", Sha256::digest(&data)) == release.sha256,
            "The downloaded file is not the one that was reviewed"
        );
        Ok(data)
    }

    async fn fetch(&self, url: &Url, max_bytes: usize) -> anyhow::Result<Vec<u8>> {
        anyhow::ensure!(allowed(&self.index_url, url), "{url} is not encrypted");
        let mut response = self
            .client
            .get(url.clone())
            .send()
            .await?
            .error_for_status()?;
        let mut data = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            anyhow::ensure!(data.len() + chunk.len() <= max_bytes, "{url} is too large");
            data.extend_from_slice(&chunk);
        }
        Ok(data)
    }
}

/// Only HTTPS, except on the server the operator chose for the catalog, so
/// that one can be tested locally.
fn allowed(index: &Url, url: &Url) -> bool {
    url.scheme() == "https" || url.origin() == index.origin()
}

fn parse_index(data: &[u8]) -> anyhow::Result<Vec<Package>> {
    let index: Index = serde_json::from_slice(data)?;
    Ok(index
        .packages
        .into_iter()
        .filter_map(|value| {
            serde_json::from_value(value)
                .inspect_err(|e| tracing::warn!("Ignoring marketplace entry: {e}"))
                .ok()
        })
        // The admin panel links to it
        .filter(|package: &Package| package.homepage.scheme() == "https")
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn package(versions: &[(&str, &str, Option<&str>)]) -> Package {
        let versions: Vec<_> = versions
            .iter()
            .map(|(version, api, withdrawn)| {
                json!({
                    "version": version, "api": api, "withdrawn": withdrawn, "size": 1,
                    "url": "https://example.com/a.rpk", "sha256": "", "permissions": ["post:write"],
                })
            })
            .collect();
        serde_json::from_value(json!({
            "kind": "plugin", "id": "a.b", "name": "A", "homepage": "https://example.com",
            "versions": versions,
        }))
        .unwrap()
    }

    #[test]
    fn offers_the_newest_version_the_server_can_run() {
        let p = package(&[
            ("1.9.0", "1.0", None),
            ("1.10.0", "1.0", None),
            ("1.11.0", "1.0", Some("bug")),
            ("2.0.0", "99.0", None),
        ]);
        let new = p.listing(None).unwrap();
        assert_eq!(
            (new.version.to_string().as_str(), new.action),
            ("1.10.0", Some("install"))
        );
        assert_eq!(p.listing(Some("1.9.0")).unwrap().action, Some("update"));
        assert_eq!(p.listing(Some("1.10.0")).unwrap().action, None);
        assert_eq!(p.listing(Some("3.0.0")).unwrap().action, None);

        assert!(p.release("1.10.0").is_ok());
        for version in ["1.11.0", "2.0.0", "5.0.0"] {
            assert!(p.release(version).is_err(), "{version}");
        }
    }

    #[test]
    fn explains_withdrawn_and_incompatible_versions() {
        let p = package(&[("1.0.0", "1.0", Some("leaks data"))]);
        assert!(p.listing(None).is_none());
        let installed = p.listing(Some("1.0.0")).unwrap();
        assert!(installed.problem.unwrap().contains("leaks data"));
        assert_eq!(installed.action, None);

        let p = package(&[("1.0.0", "99.0", None)]).listing(None).unwrap();
        assert!(p.problem.unwrap().contains("Update RustPress"));
        assert_eq!(p.action, None);
    }

    #[test]
    fn package_must_match_what_was_approved() {
        let p = package(&[("1.0.0", "1.0", None)]);
        let check = |id: &str, version: &str, permissions: &str| {
            let manifest = format!(
                "[package]\nid = {id:?}\nname = \"a\"\nversion = {version:?}\n\
                 [permissions]\nrequired = [{permissions}]\n[plugin]\napi = \"1.0\"\n"
            );
            p.versions[0].check_manifest("a.b", &toml::from_str(&manifest).unwrap())
        };
        assert!(check("a.b", "1.0.0", "\"post:write\"").is_ok());
        assert!(check("a.b", "1.0.0", "\"post:write\", \"ai:chat\"").is_err());
        assert!(check("a.b", "1.0.1", "\"post:write\"").is_err());
        assert!(check("a.c", "1.0.0", "\"post:write\"").is_err());
    }

    #[test]
    fn skips_entries_from_the_future() {
        let index = json!({ "packages": [{ "kind": "widget" }, {
            "kind": "theme", "id": "a", "name": "A", "homepage": "https://example.com",
            "versions": [], "new_field": 1,
        }]});
        let packages = parse_index(index.to_string().as_bytes()).unwrap();
        assert_eq!(packages.len(), 1);
        assert!(parse_index(b"<html>").is_err());
    }

    #[test]
    fn requires_encryption() {
        let url = |u: &str| Url::parse(u).unwrap();
        let index = url("https://example.com/index.json");
        assert!(allowed(&index, &url("https://other.com/a")));
        assert!(!allowed(&index, &url("http://example.com/a")));
        assert!(!allowed(&index, &url("file:///etc/passwd")));
        let local = url("http://127.0.0.1:8000/index.json");
        assert!(allowed(&local, &url("http://127.0.0.1:8000/a")));
        assert!(!allowed(&local, &url("http://127.0.0.1:9000/a")));
    }

    #[tokio::test]
    async fn rejects_replaced_and_oversized_files() {
        use axum::{Router, routing::get};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let app = Router::new().route("/a", get(|| async { "package" }));
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let market = Marketplace::new(&format!("{base}/index.json")).unwrap();
        let mut release = package(&[("1.0.0", "1.0", None)]).versions.remove(0);
        release.url = Url::parse(&format!("{base}/a")).unwrap();
        release.sha256 = format!("{:x}", Sha256::digest(b"package"));
        assert_eq!(market.download(&release).await.unwrap(), b"package");
        release.sha256 = format!("{:x}", Sha256::digest(b"other"));
        assert!(market.download(&release).await.is_err());
        assert!(market.fetch(&release.url, 3).await.is_err());
        assert!(market.packages().await.is_err());
    }
}
