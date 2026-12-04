//! Theme system
//!
//! A theme is a directory of templates, static assets and a `theme.toml`
//! describing its settings. Themes contain no executable code: templates are
//! rendered on the server with a bounded budget, and pages are served with a
//! policy that forbids scripts.
//!
//! ```text
//! themes/<id>/
//!   theme.toml
//!   templates/*.html
//!   assets/*
//! ```
//!
//! Themes installed from a package are kept as `themes/<id>.zip` with the same
//! contents, and are read without extracting them.

pub mod markdown;
pub mod view;

use include_dir::{Dir, include_dir};
use crate::plugin::registry::InstallOutcome;
use minijinja::{Environment, Value};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

/// Compiled into the binary so the site always has a working theme.
static DEFAULT_THEME: Dir = include_dir!("$CARGO_MANIFEST_DIR/themes/default");
pub const DEFAULT_THEME_ID: &str = "default";

/// Version of what the server offers to templates, described in THEMES.md. The
/// same rules as for plugins apply: additions raise the minor version.
pub const API_VERSION: (u32, u32) = (1, 1);

/// Setting that stores the selected theme
pub const ACTIVE_THEME_KEY: &str = "active_theme";

const MAX_THEME_FILES: usize = 500;
const MAX_THEME_BYTES: usize = 32 * 1024 * 1024;
const RENDER_FUEL: u64 = 2_000_000;

type Files = HashMap<String, Vec<u8>>;

#[derive(Debug, Clone, Deserialize)]
pub struct ThemeManifest {
    /// Same as the name of the theme's directory
    pub id: String,
    pub name: String,
    pub version: String,
    /// Theme API version the theme was made for, such as "1.0"
    pub api: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub settings: BTreeMap<String, ThemeSetting>,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SettingType {
    Text,
    Textarea,
    Color,
    Select,
    Checkbox,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ThemeSetting {
    #[serde(rename = "type")]
    pub kind: SettingType,
    pub label: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub default: String,
    #[serde(default)]
    pub options: Vec<String>,
}

impl ThemeSetting {
    /// Use the stored value if it is valid for this setting, else the default.
    fn resolve(&self, stored: Option<&String>) -> String {
        stored
            .filter(|v| self.accepts(v))
            .unwrap_or(&self.default)
            .clone()
    }

    fn accepts(&self, value: &str) -> bool {
        match self.kind {
            SettingType::Text | SettingType::Textarea => true,
            SettingType::Checkbox => matches!(value, "true" | "false"),
            SettingType::Select => self.options.iter().any(|o| o == value),
            SettingType::Color => {
                value.len() == 7
                    && value.starts_with('#')
                    && value[1..].chars().all(|c| c.is_ascii_hexdigit())
            }
        }
    }
}

pub struct Theme {
    pub id: String,
    pub manifest: ThemeManifest,
    env: Environment<'static>,
    assets: Files,
    /// Changes whenever an asset changes, for cache busting
    asset_version: String,
}

impl Theme {
    fn from_files(mut files: Files) -> anyhow::Result<Self> {
        let manifest = files
            .remove("theme.toml")
            .ok_or_else(|| anyhow::anyhow!("theme.toml is missing"))?;
        let manifest: ThemeManifest = toml::from_str(std::str::from_utf8(&manifest)?)?;
        anyhow::ensure!(valid_id(&manifest.id), "invalid theme ID");
        anyhow::ensure!(
            semver::Version::parse(&manifest.version).is_ok(),
            "the theme version must look like 1.2.3"
        );
        crate::plugin::check_api("theme", &manifest.api, API_VERSION).map_err(anyhow::Error::msg)?;
        for (key, setting) in &manifest.settings {
            anyhow::ensure!(
                key.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'),
                "invalid setting name {key:?}"
            );
            anyhow::ensure!(
                setting.accepts(&setting.default),
                "invalid default for setting {key:?}"
            );
        }

        let mut env = Environment::new();
        env.set_fuel(Some(RENDER_FUEL));
        env.add_filter("date", format_date);
        env.add_filter("markdown", |text: String| {
            minijinja::Value::from_safe_string(markdown::render(&text, ""))
        });
        let mut assets = Files::new();
        for (path, content) in files {
            if let Some(name) = path.strip_prefix("templates/") {
                env.add_template_owned(name.to_string(), String::from_utf8(content)?)?;
            } else if let Some(name) = path.strip_prefix("assets/") {
                assets.insert(name.to_string(), content);
            }
        }
        anyhow::ensure!(
            env.get_template("index.html").is_ok(),
            "templates/index.html is missing"
        );

        let asset_version = hash_assets(&assets);
        let version = asset_version.clone();
        env.add_function("asset", move |path: String| {
            format!("/theme/assets/{path}?v={version}")
        });

        Ok(Self {
            id: manifest.id.clone(),
            manifest,
            env,
            assets,
            asset_version,
        })
    }

    pub fn asset(&self, path: &str) -> Option<&[u8]> {
        self.assets.get(path).map(Vec::as_slice)
    }

    pub fn setting_key(&self, name: &str) -> String {
        format!("theme.{}.{name}", self.id)
    }

    /// Theme settings with stored values applied
    pub fn settings(&self, stored: &HashMap<String, String>) -> BTreeMap<String, String> {
        self.manifest
            .settings
            .iter()
            .map(|(name, s)| (name.clone(), s.resolve(stored.get(&self.setting_key(name)))))
            .collect()
    }

    /// Color settings as CSS custom properties. Colors are validated, so the
    /// result cannot contain other CSS.
    pub fn css_variables(&self, stored: &HashMap<String, String>) -> String {
        let values = self.settings(stored);
        let variables: String = self
            .manifest
            .settings
            .iter()
            .filter(|(_, s)| s.kind == SettingType::Color)
            .map(|(name, _)| format!("--{}:{};", name.replace('_', "-"), values[name]))
            .collect();
        format!(":root{{{variables}}}")
    }

    /// Render the first template in `candidates` that the theme provides.
    pub fn render(&self, candidates: &[String], context: &Value) -> anyhow::Result<String> {
        let template = candidates
            .iter()
            .find_map(|name| self.env.get_template(name).ok())
            .map_or_else(|| self.env.get_template("index.html"), Ok)?;
        Ok(template.render(context)?)
    }

    pub fn asset_version(&self) -> &str {
        &self.asset_version
    }
}

fn hash_assets(assets: &Files) -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    assets.iter().collect::<BTreeMap<_, _>>().hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// `{{ post.date | date("%b %d, %Y") }}`
fn format_date(value: String, format: Option<String>) -> Result<String, minijinja::Error> {
    use std::fmt::Write;
    let error = |m: &'static str| minijinja::Error::new(minijinja::ErrorKind::InvalidOperation, m);
    let date = chrono::DateTime::parse_from_rfc3339(&value).map_err(|_| error("invalid date"))?;
    let mut out = String::new();
    write!(
        out,
        "{}",
        date.format(format.as_deref().unwrap_or("%Y-%m-%d"))
    )
    .map_err(|_| error("invalid date format"))?;
    Ok(out)
}

/// Loads themes from disk, falling back to the built-in one
pub struct ThemeManager {
    dir: PathBuf,
    cache: RwLock<HashMap<String, Arc<Theme>>>,
    default: Arc<Theme>,
    /// Only one theme is installed or removed at a time
    install_lock: Mutex<()>,
}

impl ThemeManager {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        let default = Theme::from_files(embedded_files(&DEFAULT_THEME)).expect("built-in theme is valid");
        Self {
            dir: dir.into(),
            cache: RwLock::default(),
            default: Arc::new(default),
            install_lock: Mutex::default(),
        }
    }

    pub fn default_theme(&self) -> Arc<Theme> {
        self.default.clone()
    }

    /// Get a theme by ID. Debug builds reload on every call so that edits show
    /// up on refresh.
    pub fn get(&self, id: &str) -> Option<Arc<Theme>> {
        if id == DEFAULT_THEME_ID {
            return Some(self.default.clone());
        }
        if !cfg!(debug_assertions)
            && let Some(theme) = self.cache.read().unwrap().get(id)
        {
            return Some(theme.clone());
        }
        match self.load(id) {
            Ok(theme) => {
                let theme = Arc::new(theme);
                self.cache
                    .write()
                    .unwrap()
                    .insert(id.to_string(), theme.clone());
                Some(theme)
            }
            Err(e) => {
                tracing::error!("Failed to load theme {id:?}: {e:#}");
                None
            }
        }
    }

    /// The selected theme, or the default if it is missing or broken
    pub fn active(&self, settings: &HashMap<String, String>) -> Arc<Theme> {
        settings
            .get(ACTIVE_THEME_KEY)
            .and_then(|id| self.get(id))
            .unwrap_or_else(|| self.default.clone())
    }

    /// IDs of all themes that can be selected
    pub fn list(&self) -> Vec<String> {
        let mut ids: Vec<String> = std::fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .map(|name| name.strip_suffix(".zip").map(str::to_string).unwrap_or(name))
            .filter(|id| id != DEFAULT_THEME_ID && valid_id(id) && self.get(id).is_some())
            .collect();
        ids.sort();
        ids.dedup();
        ids.insert(0, DEFAULT_THEME_ID.to_string());
        ids
    }

    fn load(&self, id: &str) -> anyhow::Result<Theme> {
        anyhow::ensure!(valid_id(id), "invalid theme ID");
        let root = self.dir.join(id);
        let files = if root.is_dir() {
            let mut files = Files::new();
            read_files(&root, &root, &mut files, &mut 0)?;
            files
        } else {
            read_package(&std::fs::read(self.package_path(id))?)?
        };
        let theme = Theme::from_files(files)?;
        anyhow::ensure!(theme.id == id, "theme.toml has a different ID: {:?}", theme.id);
        Ok(theme)
    }

    fn package_path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.zip"))
    }

    /// Whether a theme was installed from a package, not copied as a directory
    pub fn is_package(&self, id: &str) -> bool {
        valid_id(id) && !self.dir.join(id).is_dir() && self.package_path(id).is_file()
    }

    /// Install a theme, or update it if an older version is installed. It must
    /// have the expected ID and version, if given.
    pub fn install(
        &self,
        data: &[u8],
        expected: Option<(String, String)>,
    ) -> anyhow::Result<InstallOutcome> {
        let _guard = self.install_lock.lock().unwrap();
        let theme = Theme::from_files(read_package(data)?)?;
        let (id, version) = (&theme.id, &theme.manifest.version);
        anyhow::ensure!(
            expected.is_none_or(|(i, v)| (&i, &v) == (id, version)),
            "The package does not match its marketplace entry"
        );
        anyhow::ensure!(
            id != DEFAULT_THEME_ID && !self.dir.join(id).is_dir(),
            "The theme {id:?} already exists and was not installed from a package"
        );
        let installed = self.is_package(id).then(|| self.get(id)).flatten();
        let outcome = match installed {
            None => InstallOutcome::Installed,
            Some(old) => {
                let old = &old.manifest.version;
                anyhow::ensure!(
                    semver::Version::parse(version)? > semver::Version::parse(old)?,
                    "Version {old} is already installed"
                );
                InstallOutcome::Updated
            }
        };

        // Replace the file in one step, so that a crash cannot leave half of it
        std::fs::create_dir_all(&self.dir)?;
        let mut file = tempfile::NamedTempFile::new_in(&self.dir)?;
        file.write_all(data)?;
        file.as_file().sync_all()?;
        file.persist(self.package_path(id))?;
        self.cache
            .write()
            .unwrap()
            .insert(id.clone(), Arc::new(theme));
        Ok(outcome)
    }

    pub fn remove(&self, id: &str) -> anyhow::Result<()> {
        let _guard = self.install_lock.lock().unwrap();
        anyhow::ensure!(
            self.is_package(id),
            "Only themes that were installed from a package can be removed here"
        );
        std::fs::remove_file(self.package_path(id))?;
        self.cache.write().unwrap().remove(id);
        Ok(())
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn embedded_files(dir: &Dir) -> Files {
    let mut files: Files = dir
        .files()
        .map(|f| {
            (
                f.path().to_string_lossy().replace('\\', "/"),
                f.contents().to_vec(),
            )
        })
        .collect();
    for child in dir.dirs() {
        files.extend(embedded_files(child));
    }
    files
}

/// Read a theme package into memory. The actual sizes are limited, since the
/// ones in the archive can be forged. Names are only used as keys.
fn read_package(data: &[u8]) -> anyhow::Result<Files> {
    let mut archive = zip::ZipArchive::new(Cursor::new(data))?;
    anyhow::ensure!(archive.len() <= MAX_THEME_FILES, "theme is too large");
    let mut files = Files::new();
    let mut remaining = MAX_THEME_BYTES;
    for i in 0..archive.len() {
        let entry = archive.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name()?.to_string();
        let mut content = Vec::new();
        entry
            .take(remaining as u64 + 1)
            .read_to_end(&mut content)?;
        anyhow::ensure!(content.len() <= remaining, "theme is too large");
        remaining -= content.len();
        files.insert(name, content);
    }
    Ok(files)
}

/// Read a theme into memory. Symbolic links are skipped so that a theme cannot
/// expose files outside its directory.
fn read_files(root: &Path, dir: &Path, files: &mut Files, total: &mut usize) -> anyhow::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let path = entry.path();
        if kind.is_dir() {
            read_files(root, &path, files, total)?;
        } else if kind.is_file() {
            *total += entry.metadata()?.len() as usize;
            anyhow::ensure!(
                files.len() < MAX_THEME_FILES && *total <= MAX_THEME_BYTES,
                "theme is too large"
            );
            let name = path.strip_prefix(root)?.to_string_lossy().replace('\\', "/");
            files.insert(name, std::fs::read(&path)?);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use minijinja::context;

    fn theme(extra: &[(&str, &str)]) -> anyhow::Result<Theme> {
        let manifest = "id = \"t\"\nname = \"T\"\nversion = \"1.0.0\"\napi = \"1.0\"\n[settings.accent]\ntype = \"color\"\nlabel = \"Accent\"\ndefault = \"#112233\"\n";
        let mut files: Files = HashMap::from([
            ("theme.toml".to_string(), manifest.into()),
            ("templates/index.html".to_string(), "index".into()),
        ]);
        files.extend(extra.iter().map(|(k, v)| (k.to_string(), v.as_bytes().to_vec())));
        Theme::from_files(files)
    }

    #[test]
    fn falls_back_through_the_template_hierarchy() {
        let candidates = ["single-projects.html".to_string(), "single.html".to_string()];
        let render = |t: Theme| t.render(&candidates, &context! {}).unwrap();
        assert_eq!(render(theme(&[]).unwrap()), "index");
        let single = ("templates/single.html", "single");
        assert_eq!(render(theme(&[single]).unwrap()), "single");
        let specific = ("templates/single-projects.html", "project");
        assert_eq!(render(theme(&[single, specific]).unwrap()), "project");
    }

    #[test]
    fn invalid_colors_never_reach_css() {
        let t = theme(&[]).unwrap();
        let css = |v: &str| t.css_variables(&HashMap::from([("theme.t.accent".into(), v.into())]));
        assert_eq!(css("#abcdef"), ":root{--accent:#abcdef;}");
        assert_eq!(css("red;}body{display:none"), ":root{--accent:#112233;}");
    }

    #[test]
    fn markdown_filter_renders_safe_html() {
        let t = theme(&[("templates/a.html", "{{ x | markdown }}")]).unwrap();
        let html = |x: &str| t.render(&["a.html".into()], &context! { x }).unwrap();
        assert!(html("By [me](https://example.com)").contains("href=\"https://example.com\""));
        let unsafe_html = html("[a](javascript:alert(1)) <script>alert(1)</script>");
        assert!(!unsafe_html.contains("javascript:") && !unsafe_html.contains("<script"));
        assert_eq!(html(""), "");
    }

    #[test]
    fn templates_escape_output_and_cannot_run_forever() {
        let t = theme(&[
            ("templates/a.html", "{{ x }}"),
            ("templates/b.html", "{% for i in range(9999) %}{% for j in range(9999) %}{{ j }}{% endfor %}{% endfor %}"),
        ])
        .unwrap();
        let html = t.render(&["a.html".into()], &context! { x => "<script>" });
        assert_eq!(html.unwrap(), "&lt;script&gt;");
        assert!(t.render(&["b.html".into()], &context! {}).is_err());
    }

    fn package(id: &str, version: &str, api: &str, body: &[u8]) -> Vec<u8> {
        let manifest = format!("id = {id:?}\nname = \"P\"\nversion = {version:?}\napi = {api:?}\n");
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, content) in [
            ("theme.toml", manifest.as_bytes()),
            ("templates/index.html", b"v"),
            ("assets/a", body),
        ] {
            zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(content).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn packages_can_be_installed_updated_and_removed() {
        let dir = tempfile::tempdir().unwrap();
        let manager = ThemeManager::new(dir.path());
        let install = |data: &[u8]| manager.install(data, None);
        let v1 = package("p", "1.0.0", "1.0", b"");
        assert_eq!(install(&v1).unwrap(), InstallOutcome::Installed);
        assert!(install(&v1).is_err());
        assert_eq!(
            install(&package("p", "1.1.0", "1.0", b"")).unwrap(),
            InstallOutcome::Updated
        );

        // Also after a restart
        let manager = ThemeManager::new(dir.path());
        assert_eq!(manager.list(), [DEFAULT_THEME_ID, "p"]);
        assert_eq!(manager.get("p").unwrap().manifest.version, "1.1.0");
        manager.remove("p").unwrap();
        assert!(manager.get("p").is_none());
        assert!(manager.remove(DEFAULT_THEME_ID).is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn sample_themes_are_valid() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../theme_samples");
        for entry in std::fs::read_dir(dir).unwrap() {
            let id = entry.unwrap().file_name().into_string().unwrap();
            ThemeManager::new(dir).load(&id).unwrap();
        }
    }

    #[test]
    fn rejects_bad_packages() {
        let dir = tempfile::tempdir().unwrap();
        let manager = ThemeManager::new(dir.path());
        std::fs::create_dir(dir.path().join("mine")).unwrap();
        for (id, version, api) in [
            ("../x", "1.0.0", "1.0"),
            (DEFAULT_THEME_ID, "9.0.0", "1.0"),
            ("mine", "1.0.0", "1.0"),
            ("p", "1", "1.0"),
            ("p", "1.0.0", "99.0"),
        ] {
            let data = package(id, version, api, b"");
            assert!(manager.install(&data, None).is_err(), "{id} {version} {api}");
        }
        let expected = Some(("other".to_string(), "1.0.0".to_string()));
        let data = package("p", "1.0.0", "1.0", b"");
        assert!(manager.install(&data, expected).is_err());
        let bomb = package("p", "1.0.0", "1.0", &vec![0; MAX_THEME_BYTES]);
        assert!(bomb.len() < 1024 * 1024);
        assert!(manager.install(&bomb, None).is_err());
        assert!(manager.install(b"not a zip", None).is_err());
    }

    #[test]
    fn rejects_unsafe_ids_and_uses_default_for_missing_themes() {
        let manager = ThemeManager::new("does-not-exist");
        for id in ["../x", "a/b", "", "missing"] {
            assert!(manager.get(id).is_none(), "{id}");
        }
        let settings = HashMap::from([(ACTIVE_THEME_KEY.to_string(), "missing".to_string())]);
        assert_eq!(manager.active(&settings).id, DEFAULT_THEME_ID);
        assert_eq!(manager.list(), [DEFAULT_THEME_ID]);
    }
}
