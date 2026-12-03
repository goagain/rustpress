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
    /// Human-readable plugin name
    pub name: String,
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

/// Plugin update analysis result
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PluginUpdateAnalysis {
    pub plugin_id: String,
    pub current_version: String,
    pub new_version: String,
    pub status: PluginUpdateStatus,
    pub new_required_permissions: Vec<String>,
    pub new_optional_permissions: Vec<String>,
    pub message: String,
}

/// Plugin update status
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum PluginUpdateStatus {
    /// Update can proceed without issues
    Safe,
    /// Update requires permission review
    NeedsReview,
    /// Update would break security (should not be allowed)
    SecurityViolation,
}

/// Approve plugin permissions request
#[derive(Debug, Deserialize, ToSchema)]
pub struct ApprovePluginPermissionsRequest {
    pub approved_permissions: std::collections::HashMap<String, bool>,
}
