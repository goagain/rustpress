use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Plugin manifest structure (TOML format)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginManifest {
    /// Package information
    pub package: PackageInfo,
    /// Permissions configuration
    #[serde(default)]
    pub permissions: ManifestPermissions,
    /// Plugin configuration
    pub plugin: PluginConfig,
    /// Content types that exist while the plugin is enabled
    #[serde(default)]
    pub content_types: Vec<crate::content::ContentType>,
    /// Filled in by the administrator
    #[serde(default)]
    pub settings: Vec<crate::plugin::settings::SettingDefinition>,
    /// Shown on the login page if the plugin has the login hooks
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login: Option<ManifestLogin>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManifestLogin {
    /// Name of the other site, such as "Google"
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginConfig {
    /// Binary file name
    #[serde(default)]
    pub binary: Option<String>,
    /// Plugin API version the plugin was built for, such as "1.0"
    pub api: String,
    /// Hooks that this plugin wants to register
    #[serde(default)]
    pub hooks: Vec<String>,
}

/// Package information in manifest
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PackageInfo {
    /// Unique plugin identifier (e.g., "com.rui.editor")
    pub id: String,
    /// Name of the crate
    pub name: String,
    /// Name for people
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Plugin version
    pub version: String,
    /// Plugin description
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Author information
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
}

/// Manifest permissions section
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ManifestPermissions {
    /// Required permissions that must be granted
    #[serde(default)]
    pub required: Vec<String>,
    /// Optional permissions that can be granted
    #[serde(default)]
    pub optional: Vec<String>,
}

/// Plugin installation request (RPK file upload)
#[derive(Debug, Deserialize, ToSchema)]
pub struct PluginInstallRequest {
    /// Plugin RPK file (base64 encoded)
    pub rpk_data: String,
    /// Optional: Permission grants during installation
    #[serde(default)]
    pub permission_grants: std::collections::HashMap<String, bool>,
}

/// Plugin permission info
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PluginPermissionInfo {
    pub permission: String,
    pub is_granted: bool,
    pub permission_type: String, // "required" or "optional"
    pub description: Option<String>,
}

/// Plugin permissions list response
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct PluginPermissionsResponse {
    pub plugin_id: String,
    pub permissions: Vec<PluginPermissionInfo>,
}

/// Update plugin permissions request
#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdatePluginPermissionsRequest {
    pub permissions: std::collections::HashMap<String, bool>,
}

/// Plugin status enum
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum PluginStatus {
    /// Plugin is enabled and running
    #[serde(rename = "enabled")]
    Enabled,
    /// Plugin is disabled
    #[serde(rename = "disabled")]
    Disabled,
    /// Plugin is pending permission review after update
    #[serde(rename = "pending_review")]
    PendingReview,
}

/// Approve plugin permissions request
#[derive(Debug, Deserialize, ToSchema)]
pub struct ApprovePluginPermissionsRequest {
    pub approved_permissions: std::collections::HashMap<String, bool>,
}
