use anyhow::{Context, Result};
use colored::*;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub fn build_plugin(release: &bool, output_dir: &Path) -> Result<String> {
    println!("{}", "Building Rustpress plugin...".cyan().bold());

    // Check if we're in a plugin directory (has Cargo.toml)
    if !Path::new("Cargo.toml").exists() {
        anyhow::bail!("Not in a plugin directory. Make sure you're in a directory with Cargo.toml");
    }

    // Check the metadata first, so that mistakes show up before the long build
    let cargo_toml =
        fs::read_to_string("Cargo.toml").with_context(|| "Failed to read Cargo.toml")?;
    let (plugin_name, manifest) = generate_manifest(&cargo_toml, &api_version(Path::new("wit"))?)?;

    // Build the plugin for wasm32-wasip2 target
    let mut cargo_cmd = Command::new("cargo");
    cargo_cmd.arg("build");
    cargo_cmd.arg("--target").arg("wasm32-wasip2");
    // Cargo reports the files it built on stdout, and still shows errors on stderr
    cargo_cmd.arg("--message-format=json-render-diagnostics");

    if *release {
        cargo_cmd.arg("--release");
        println!("  Building in release mode...");
    } else {
        println!("  Building in debug mode...");
    }

    let output = cargo_cmd
        .stderr(Stdio::inherit())
        .output()
        .with_context(|| "Failed to run cargo build")?;

    if !output.status.success() {
        anyhow::bail!("Cargo build failed");
    }

    let wasm_file = find_wasm(
        &String::from_utf8_lossy(&output.stdout),
        &fs::canonicalize("Cargo.toml")?,
    )
    .with_context(|| {
        "Cargo did not build a .wasm file. Cargo.toml needs crate-type = [\"cdylib\"] under [lib]"
    })?;
    println!("  Found plugin binary: {}", wasm_file.display());

    // Copy to plugin.wasm in output directory
    let plugin_wasm_path = output_dir.join("plugin.wasm");
    fs::copy(&wasm_file, &plugin_wasm_path).with_context(|| {
        format!(
            "Failed to copy {} to {}",
            wasm_file.display(),
            plugin_wasm_path.display()
        )
    })?;

    println!(
        "  ✅ Plugin binary copied to: {}",
        plugin_wasm_path.display()
    );

    let manifest_path = output_dir.join("manifest.toml");
    fs::write(&manifest_path, manifest)
        .with_context(|| format!("Failed to write {}", manifest_path.display()))?;
    println!(
        "  📋 Generated manifest.toml at {}",
        manifest_path.display()
    );

    println!("{}", "✅ Plugin built successfully!".green().bold());
    println!("  📦 Binary: plugin.wasm");
    println!("  📋 Manifest: manifest.toml");

    Ok(plugin_name)
}

/// Find the .wasm file of the package at `manifest_path` in Cargo's JSON messages.
/// The target directory is configurable and can contain old builds, so its
/// location is never guessed.
fn find_wasm(messages: &str, manifest_path: &Path) -> Option<PathBuf> {
    messages
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|message| {
            message["reason"] == "compiler-artifact"
                && message["manifest_path"]
                    .as_str()
                    .and_then(|path| fs::canonicalize(path).ok())
                    .is_some_and(|path| path == manifest_path)
        })
        .find_map(|message| {
            message["filenames"]
                .as_array()?
                .iter()
                .filter_map(|file| file.as_str())
                .find(|file| file.ends_with(".wasm"))
                .map(PathBuf::from)
        })
}

/// Version of the plugin API in the plugin's `wit` directory, such as "1.0".
/// The server uses it to explain why a plugin is incompatible.
fn api_version(wit_dir: &Path) -> Result<String> {
    for entry in fs::read_dir(wit_dir).with_context(|| "No wit directory found")? {
        let content = fs::read_to_string(entry?.path()).unwrap_or_default();
        if let Some(version) = parse_api_version(&content) {
            return Ok(version);
        }
    }
    anyhow::bail!(
        "wit/ does not contain a versioned plugin API. Run 'cargo rustpress plugin update'"
    )
}

fn parse_api_version(wit: &str) -> Option<String> {
    let version = wit
        .lines()
        .find_map(|line| line.trim().strip_prefix("package rustpress:plugin@"))?
        .trim_end_matches(';');
    let mut parts = version.split('.');
    Some(format!("{}.{}", parts.next()?, parts.next()?))
}

/// Returns the plugin name and the content of manifest.toml
fn generate_manifest(cargo_toml: &str, api_version: &str) -> Result<(String, String)> {
    let cargo_toml: toml::Value =
        toml::from_str(cargo_toml).with_context(|| "Failed to parse Cargo.toml")?;

    // Extract package information
    let package = cargo_toml
        .get("package")
        .and_then(|p| p.as_table())
        .with_context(|| "No [package] section found in Cargo.toml")?;

    let name = package
        .get("name")
        .and_then(|n| n.as_str())
        .with_context(|| "No name field in [package] section")?;

    let version = package
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or("0.1.0");

    let description = package
        .get("description")
        .and_then(|d| d.as_str())
        .unwrap_or("");

    // Extract rustpress metadata
    let mut manifest = toml::value::Table::new();

    // Initialize tables
    let mut package_table = toml::value::Table::new();
    package_table.insert("name".to_string(), toml::Value::String(name.to_string()));
    package_table.insert(
        "version".to_string(),
        toml::Value::String(version.to_string()),
    );
    package_table.insert(
        "description".to_string(),
        toml::Value::String(description.to_string()),
    );

    let mut plugin_table = toml::value::Table::new();
    plugin_table.insert(
        "binary".to_string(),
        toml::Value::String("plugin.wasm".to_string()),
    );

    plugin_table.insert(
        "api".to_string(),
        toml::Value::String(api_version.to_string()),
    );

    // Extract metadata from [package.metadata.rustpress]
    let metadata = package
        .get("metadata")
        .and_then(|m| m.get("rustpress"))
        .and_then(|r| r.as_table());

    // The server refuses plugins without an ID
    let package_id = metadata
        .and_then(|m| m.get("package-id"))
        .and_then(|p| p.as_str())
        .filter(|id| !id.is_empty())
        .with_context(|| "Cargo.toml has no package-id under [package.metadata.rustpress]")?;
    package_table.insert(
        "id".to_string(),
        toml::Value::String(package_id.to_string()),
    );

    if let Some(metadata) = metadata {
        // Title
        if let Some(title) = metadata.get("title").and_then(|t| t.as_str()) {
            package_table.insert("title".to_string(), toml::Value::String(title.to_string()));
        }

        // Author
        if let Some(author) = metadata.get("author").and_then(|a| a.as_str()) {
            package_table.insert(
                "author".to_string(),
                toml::Value::String(author.to_string()),
            );
        }

        // Icon
        if let Some(icon) = metadata.get("icon").and_then(|i| i.as_str()) {
            package_table.insert("icon".to_string(), toml::Value::String(icon.to_string()));
        }

        // Hooks
        if let Some(hooks) = metadata.get("hooks").and_then(|h| h.as_array()) {
            let hook_strings: Vec<toml::Value> = hooks
                .iter()
                .filter_map(|h| h.as_str())
                .map(|s| toml::Value::String(s.to_string()))
                .collect();
            if !hook_strings.is_empty() {
                plugin_table.insert("hooks".to_string(), toml::Value::Array(hook_strings));
            }
        }

        // Content types are copied as they are
        if let Some(content_types) = metadata.get("content-types") {
            manifest.insert("content_types".to_string(), content_types.clone());
        }

        // So are settings
        if let Some(settings) = metadata.get("settings") {
            manifest.insert("settings".to_string(), settings.clone());
        }

        // And the label for the login page
        if let Some(login) = metadata.get("login") {
            manifest.insert("login".to_string(), login.clone());
        }

        // Permissions
        if let Some(permissions) = metadata.get("permissions").and_then(|p| p.as_table()) {
            let mut perms_table = toml::value::Table::new();

            // Required permissions
            if let Some(required) = permissions.get("required").and_then(|r| r.as_array()) {
                let required_strings: Vec<toml::Value> = required
                    .iter()
                    .filter_map(|p| p.as_str())
                    .map(|s| toml::Value::String(s.to_string()))
                    .collect();
                if !required_strings.is_empty() {
                    perms_table
                        .insert("required".to_string(), toml::Value::Array(required_strings));
                }
            }

            // Optional permissions
            if let Some(optional) = permissions.get("optional").and_then(|o| o.as_array()) {
                let optional_strings: Vec<toml::Value> = optional
                    .iter()
                    .filter_map(|p| p.as_str())
                    .map(|s| toml::Value::String(s.to_string()))
                    .collect();
                if !optional_strings.is_empty() {
                    perms_table
                        .insert("optional".to_string(), toml::Value::Array(optional_strings));
                }
            }

            if !perms_table.is_empty() {
                manifest.insert("permissions".to_string(), toml::Value::Table(perms_table));
            }
        }
    }

    // Dependencies section (always include rustpress-sdk)
    // Add tables to manifest
    manifest.insert("package".to_string(), toml::Value::Table(package_table));
    manifest.insert("plugin".to_string(), toml::Value::Table(plugin_table));

    // Generate TOML content
    let manifest_content = toml::to_string_pretty(&manifest)
        .with_context(|| "Failed to serialize manifest to TOML")?;

    Ok((name.to_string(), manifest_content))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_api_version() {
        let wit = "/// Docs\npackage rustpress:plugin@1.12.3;\n";
        assert_eq!(parse_api_version(wit).as_deref(), Some("1.12"));
        assert_eq!(parse_api_version("package rustpress:plugin;"), None);
    }

    #[test]
    fn the_embedded_api_has_a_version() {
        let wit = include_str!("../../../wit/world.wit");
        assert!(parse_api_version(wit).is_some());
    }

    #[test]
    fn the_manifest_needs_a_package_id() {
        let cargo_toml = "[package]\nname = \"demo\"\nversion = \"1.2.3\"\n";
        assert!(generate_manifest(cargo_toml, "1.0").is_err());

        let cargo_toml = format!(
            "{cargo_toml}[package.metadata.rustpress]\npackage-id = \"com.example.demo\"\n"
        );
        let (name, manifest) = generate_manifest(&cargo_toml, "1.0").unwrap();
        assert_eq!(name, "demo");
        let manifest: toml::Value = toml::from_str(&manifest).unwrap();
        assert_eq!(manifest["package"]["id"].as_str(), Some("com.example.demo"));
        assert_eq!(manifest["package"]["version"].as_str(), Some("1.2.3"));
        assert_eq!(manifest["plugin"]["api"].as_str(), Some("1.0"));
    }

    #[test]
    fn finds_the_wasm_file_of_the_plugin_only() {
        let dir = tempfile::tempdir().unwrap();
        let message = |package: &str, file: &str| {
            let manifest = dir.path().join(format!("{package}.toml"));
            fs::write(&manifest, "").unwrap();
            serde_json::json!({
                "reason": "compiler-artifact",
                "manifest_path": manifest,
                "filenames": [file],
            })
            .to_string()
        };
        let messages = [
            message("dependency", "/elsewhere/dependency.wasm"),
            "not JSON".to_string(),
            message("plugin", "/elsewhere/plugin.wasm"),
        ]
        .join("\n");
        let find = |package: &str| {
            let path = dir.path().join(format!("{package}.toml"));
            find_wasm(&messages, &fs::canonicalize(path).unwrap())
        };
        assert_eq!(find("plugin"), Some("/elsewhere/plugin.wasm".into()));

        fs::write(dir.path().join("other.toml"), "").unwrap();
        assert_eq!(find("other"), None);
    }
}
