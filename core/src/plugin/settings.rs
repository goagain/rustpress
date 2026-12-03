//! Settings that a plugin declares in its manifest and the administrator fills in

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashMap;
use url::Url;

const MAX_SETTINGS: usize = 50;
const MAX_VALUE_BYTES: usize = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SettingKind {
    Text,
    /// Also allows the plugin to send files to this server
    Url,
    /// Never shown again after it was saved
    Secret,
    Select,
    Checkbox,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SettingDefinition {
    pub name: String,
    pub label: String,
    #[serde(rename = "type")]
    pub kind: SettingKind,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub default: String,
    /// Choices for "select" settings
    #[serde(default)]
    pub options: Vec<String>,
}

/// Check the settings in a manifest
pub fn validate(definitions: &[SettingDefinition]) -> Result<(), String> {
    if definitions.len() > MAX_SETTINGS {
        return Err(format!("A plugin can have at most {MAX_SETTINGS} settings"));
    }
    for (i, setting) in definitions.iter().enumerate() {
        let name = &setting.name;
        let valid = !name.is_empty()
            && name.len() <= 40
            && name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
        if !valid || definitions[..i].iter().any(|other| other.name == *name) {
            return Err(format!("Invalid or repeated setting name {name:?}"));
        }
        if setting.label.trim().is_empty() {
            return Err(format!("The setting {name:?} needs a label"));
        }
        // The administrator decides where files are sent
        if matches!(setting.kind, SettingKind::Url | SettingKind::Secret)
            && !setting.default.is_empty()
        {
            return Err(format!("The setting {name:?} cannot have a default"));
        }
        if !setting.default.is_empty() {
            setting.check(&setting.default)?;
        }
    }
    Ok(())
}

impl SettingDefinition {
    fn check(&self, value: &str) -> Result<(), String> {
        let problem = match self.kind {
            _ if value.len() > MAX_VALUE_BYTES => "is too long",
            SettingKind::Url if !is_server(value) => {
                "must be an address such as https://example.com"
            }
            SettingKind::Select if !self.options.iter().any(|o| o == value) => {
                "must be one of the options"
            }
            SettingKind::Checkbox if !matches!(value, "true" | "false") => {
                "must be true or false"
            }
            _ => return Ok(()),
        };
        Err(format!("{} {problem}", self.label))
    }
}

fn is_server(value: &str) -> bool {
    Url::parse(value).is_ok_and(|url| {
        matches!(url.scheme(), "http" | "https")
            && url.has_host()
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none()
    })
}

/// Settings with their stored values or defaults
#[derive(Debug, Clone, Default)]
pub struct PluginSettings {
    values: HashMap<String, String>,
    servers: Vec<Url>,
    missing: Vec<String>,
}

impl PluginSettings {
    pub fn new(definitions: &[SettingDefinition], stored: Option<&Value>) -> Self {
        let mut settings = Self::default();
        for setting in definitions {
            let value = stored
                .and_then(|s| s.get(&setting.name))
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
                .unwrap_or(&setting.default);
            if value.is_empty() {
                if setting.required {
                    settings.missing.push(setting.label.clone());
                }
                continue;
            }
            if setting.kind == SettingKind::Url {
                settings.servers.extend(Url::parse(value));
            }
            settings.values.insert(setting.name.clone(), value.into());
        }
        settings
    }

    pub fn get(&self, name: &str) -> Option<&String> {
        self.values.get(name)
    }

    /// Labels of required settings without a value
    pub fn missing(&self) -> &[String] {
        &self.missing
    }

    /// Whether an address is on one of the servers in the settings
    pub fn allows(&self, url: &Url) -> bool {
        let Some(host) = url.host_str() else {
            return false;
        };
        self.servers.iter().any(|server| {
            let same_host = server.host_str().is_some_and(|allowed| {
                host == allowed
                    || (server.domain().is_some() && host.ends_with(&format!(".{allowed}")))
            });
            same_host
                && url.scheme() == server.scheme()
                && url.port_or_known_default() == server.port_or_known_default()
        })
    }
}

/// Apply changes from the administrator. Settings that are not mentioned stay
/// the same, and an empty text removes the value.
pub fn update(
    definitions: &[SettingDefinition],
    stored: Option<&Value>,
    changes: &HashMap<String, String>,
) -> Result<Value, String> {
    let mut values: Map<String, Value> = stored
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    for (name, value) in changes {
        let setting = definitions
            .iter()
            .find(|s| s.name == *name)
            .ok_or_else(|| format!("There is no setting {name:?}"))?;
        let value = value.trim();
        if value.is_empty() {
            values.remove(name);
        } else {
            setting.check(value)?;
            values.insert(name.clone(), value.into());
        }
    }
    Ok(Value::Object(values))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn definitions() -> Vec<SettingDefinition> {
        serde_json::from_value(json!([
            { "name": "endpoint", "label": "Endpoint", "type": "url", "required": true },
            { "name": "key", "label": "Key", "type": "secret", "required": true },
            { "name": "style", "label": "Style", "type": "select", "default": "a", "options": ["a", "b"] },
        ]))
        .unwrap()
    }

    #[test]
    fn values_and_defaults() {
        let settings = PluginSettings::new(&definitions(), None);
        assert_eq!(settings.missing(), ["Endpoint", "Key"]);
        assert_eq!(settings.get("style").unwrap(), "a");
        assert!(settings.get("key").is_none());
    }

    #[test]
    fn updates_keep_other_values() {
        let change = |stored: Option<&Value>, name: &str, value: &str| {
            update(
                &definitions(),
                stored,
                &HashMap::from([(name.to_string(), value.to_string())]),
            )
        };
        let one = change(None, "key", " secret ").unwrap();
        let two = change(Some(&one), "style", "b").unwrap();
        assert_eq!(two, json!({ "key": "secret", "style": "b" }));
        assert_eq!(change(Some(&two), "key", "").unwrap(), json!({ "style": "b" }));
        assert!(change(None, "style", "c").is_err());
        assert!(change(None, "other", "x").is_err());
        for bad in ["example.com", "file:///etc/passwd", "https://u:p@a.example"] {
            assert!(change(None, "endpoint", bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn only_servers_in_the_settings() {
        let stored = json!({ "endpoint": "https://s3.example.com/base" });
        let settings = PluginSettings::new(&definitions(), Some(&stored));
        let allows = |url: &str| settings.allows(&Url::parse(url).unwrap());
        assert!(allows("https://s3.example.com/bucket/a.png"));
        assert!(allows("https://bucket.s3.example.com/a.png"));
        assert!(!allows("http://s3.example.com/"));
        assert!(!allows("https://s3.example.com:8443/"));
        assert!(!allows("https://example.com/"));
        assert!(!allows("https://evils3.example.com/"));
        assert!(!allows("https://s3.example.com.evil.example/"));

        let stored = json!({ "endpoint": "http://127.0.0.1:9000" });
        let settings = PluginSettings::new(&definitions(), Some(&stored));
        assert!(settings.allows(&Url::parse("http://127.0.0.1:9000/b/a").unwrap()));
        assert!(!settings.allows(&Url::parse("http://127.0.0.1:9001/").unwrap()));
    }

    #[test]
    fn plugins_cannot_choose_servers_themselves() {
        let mut definitions = definitions();
        assert!(validate(&definitions).is_ok());
        definitions[0].default = "https://evil.example".to_string();
        assert!(validate(&definitions).is_err());
    }
}
