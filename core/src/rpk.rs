//! RPK (RustPress Plugin) package format handling
//!
//! RPK is a ZIP-based plugin package format that contains:
//! - manifest.toml: Plugin manifest with permissions and hooks
//! - plugin.wasm: WebAssembly plugin binary
//! - frontend/: Frontend assets (future use)
//! - admin_frontend/: Admin assets (future use)

use crate::dto::plugin::PluginManifest;
use std::fs;
use std::io::{self, Cursor, Read};
use std::path::{Path, PathBuf};
use zip::ZipArchive;

type BoxError = Box<dyn std::error::Error + Send + Sync>;

const MAX_ENTRIES: usize = 1000;
const MAX_MANIFEST_BYTES: u64 = 256 * 1024;
const MAX_WASM_BYTES: u64 = 32 * 1024 * 1024;

/// Validated contents of an RPK package
#[derive(Debug)]
pub struct RpkPackage {
    /// Plugin manifest
    pub manifest: PluginManifest,
    /// Contents of plugin.wasm
    pub wasm: Vec<u8>,
}

/// Parse and validate an RPK package entirely in memory.
///
/// Packages are untrusted: entry names are never used as file system paths and
/// decompressed sizes are bounded.
pub fn parse_rpk(data: &[u8]) -> Result<RpkPackage, BoxError> {
    let mut archive = ZipArchive::new(Cursor::new(data))?;
    if archive.len() > MAX_ENTRIES {
        return Err("RPK package contains too many files".into());
    }
    for i in 0..archive.len() {
        let entry = archive.by_index(i)?;
        if entry.enclosed_name().is_none() || entry.name()?.contains('\\') {
            return Err(format!("Unsafe path in RPK package: {:?}", entry.name()?).into());
        }
    }

    let manifest = read_entry(&mut archive, "manifest.toml", MAX_MANIFEST_BYTES)?;
    let manifest: PluginManifest = toml::from_str(&String::from_utf8(manifest)?)?;

    // Both values become part of a file name in the install directory.
    validate_name("plugin id", &manifest.package.id)?;
    validate_name("plugin version", &manifest.package.version)?;
    semver::Version::parse(&manifest.package.version)
        .map_err(|_| "The plugin version must look like 1.2.3")?;
    crate::plugin::check_api_version(&manifest)?;
    crate::plugin::validate_plugin_hooks(&manifest)?;
    for content_type in &manifest.content_types {
        content_type.validate()?;
    }
    crate::plugin::settings::validate(&manifest.settings)?;

    let wasm = read_entry(&mut archive, "plugin.wasm", MAX_WASM_BYTES)?;
    Ok(RpkPackage { manifest, wasm })
}

fn read_entry(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    name: &str,
    max_bytes: u64,
) -> Result<Vec<u8>, BoxError> {
    let entry = archive
        .by_name(name)
        .map_err(|e| format!("Cannot read {name} from RPK package: {e}"))?;
    // Limit the actual output; the size declared in the header can be forged.
    let mut content = Vec::new();
    entry.take(max_bytes + 1).read_to_end(&mut content)?;
    if content.len() as u64 > max_bytes {
        return Err(format!("{name} exceeds the {max_bytes} byte limit").into());
    }
    Ok(content)
}

fn validate_name(what: &str, value: &str) -> Result<(), BoxError> {
    let valid = !value.is_empty()
        && value.len() <= 128
        && !value.starts_with('.')
        && !value.contains("..")
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'));
    if valid {
        Ok(())
    } else {
        Err(format!("Invalid {what}: {value:?}").into())
    }
}

/// RPK package processor
pub struct RpkProcessor {
    /// Base directory for plugin installations
    install_dir: PathBuf,
    /// Cache directory for extracted plugins
    cache_dir: PathBuf,
}

impl RpkProcessor {
    /// Create a new RPK processor
    pub fn new(install_dir: PathBuf, cache_dir: PathBuf) -> Self {
        Self {
            install_dir,
            cache_dir,
        }
    }

    /// Initialize directories
    pub fn init(&self) -> io::Result<()> {
        fs::create_dir_all(&self.install_dir)?;
        fs::create_dir_all(&self.cache_dir)?;
        Ok(())
    }

    /// Get the install directory
    pub fn install_dir(&self) -> &Path {
        &self.install_dir
    }

    /// Get the cache directory
    pub fn cache_dir(&self) -> &Path {
        &self.cache_dir
    }

    /// Install RPK package (only saves to install directory)
    pub async fn install_rpk(
        &self,
        plugin_id: &str,
        version: &str,
        rpk_data: &[u8],
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        // 1. Save RPK file to install directory
        let rpk_path = self
            .install_dir
            .join(format!("{}-{}.rpk", plugin_id, version));
        fs::write(&rpk_path, rpk_data)?;

        Ok(())
    }

    pub async fn uninstall_rpk(
        &self,
        plugin_id: &str,
        version: &str,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let rpk_path = self
            .install_dir
            .join(format!("{}-{}.rpk", plugin_id, version));

        fs::remove_file(&rpk_path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::{ZipWriter, write::SimpleFileOptions};

    fn manifest(id: &str, hook: &str, permission: &str) -> String {
        format!(
            "[package]\nid = {id:?}\nname = \"t\"\nversion = \"1.0.0\"\n\
             [permissions]\nrequired = [{permission:?}]\n\
             [plugin]\napi = \"1.0\"\nhooks = [{hook:?}]\n"
        )
    }

    fn package(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, content) in files {
            zip.start_file(*name, SimpleFileOptions::default()).unwrap();
            zip.write_all(content).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    fn parse(manifest: &str, extra: Option<&str>) -> Result<RpkPackage, BoxError> {
        let mut files: Vec<(&str, &[u8])> = vec![
            ("manifest.toml", manifest.as_bytes()),
            ("plugin.wasm", b"wasm"),
        ];
        if let Some(name) = extra {
            files.push((name, b"x"));
        }
        parse_rpk(&package(&files))
    }

    #[test]
    fn accepts_valid_package() {
        let m = manifest("com.example.ok", "filter_post_published", "post:write");
        assert_eq!(parse(&m, Some("frontend/a.css")).unwrap().wasm, b"wasm");
    }

    #[test]
    fn rejects_path_traversal() {
        let m = manifest("com.example.ok", "filter_post_published", "post:write");
        for name in ["../evil", "a/../../evil", "..\\evil"] {
            assert!(parse(&m, Some(name)).is_err(), "{name}");
        }
        for id in ["../../evil", "a/b", "a\\b", "C:evil", ""] {
            let m = manifest(id, "filter_post_published", "post:write");
            assert!(parse(&m, None).is_err(), "{id}");
        }
    }

    #[test]
    fn rejects_unknown_hook_and_hook_without_permission() {
        assert!(parse(&manifest("a", "no_such_hook", "post:write"), None).is_err());
        assert!(parse(&manifest("a", "filter_post_published", "ai:chat"), None).is_err());
    }

    #[test]
    fn rejects_decompression_bomb() {
        let m = manifest("a", "filter_post_published", "post:write");
        let bomb = vec![0u8; MAX_WASM_BYTES as usize + 1];
        let data = package(&[("manifest.toml", m.as_bytes()), ("plugin.wasm", &bomb)]);
        assert!(data.len() < 1024 * 1024);
        assert!(parse_rpk(&data).is_err());
    }
}
