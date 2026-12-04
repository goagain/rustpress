//! Hook Registry - Gatekeeper for Plugin Security
//!
//! This module defines the "Host Side Truth" for hook permissions.
//! Each hook is explicitly defined with its required permissions to prevent
//! data leakage vulnerabilities.

use std::collections::HashMap;

/// Hook definition with permission requirements
#[derive(Debug, Clone)]
pub struct HookDef {
    pub name: &'static str,
    pub required_perm: Option<&'static str>, // Required permission for this hook
    pub description: &'static str,
}

/// Hook registry that defines all valid hooks and their permission requirements
pub struct HookRegistry;

impl HookRegistry {
    /// Get all valid hook definitions (Host Side Truth)
    pub fn get_hook_definitions() -> HashMap<String, HookDef> {
        let mut map = HashMap::new();

        // === Content-Related Hooks ===
        // These hooks carry sensitive post content data
        map.insert(
            "filter_post_published".into(),
            HookDef {
                name: "filter_post_published",
                required_perm: Some("post:write"),
                description: "Called before a new post is saved, and can change it",
            },
        );

        // === AI Hooks ===
        map.insert(
            "action_ai_token_used".into(),
            HookDef {
                name: "action_ai_token_used",
                required_perm: Some("ai:usage"),
                description: "Triggered after any plugin uses AI (receives token usage)",
            },
        );

        // === Media Hooks ===
        map.insert(
            "store_media".into(),
            HookDef {
                name: "store_media",
                required_perm: Some("media:store"),
                description: "Called to store files outside this server",
            },
        );
        map.insert(
            "delete_media".into(),
            HookDef {
                name: "delete_media",
                required_perm: Some("media:store"),
                description: "Called when an administrator deletes a file that the plugin stored",
            },
        );

        // === Login Hooks ===
        map.insert(
            "start_login".into(),
            HookDef {
                name: "start_login",
                required_perm: Some("user:login"),
                description: "Called when someone signs in with an account on another site",
            },
        );
        map.insert(
            "finish_login".into(),
            HookDef {
                name: "finish_login",
                required_perm: Some("user:login"),
                description: "Called when the other site sends the person back",
            },
        );

        // To add a hook, add an interface to wit/hooks.wit, export it from the
        // plugin-host world, and call it from PluginRegistry.

        map
    }

    /// Check if a hook name is valid (defined in registry)
    pub fn is_valid_hook(hook_name: &str) -> bool {
        Self::get_hook_definitions().contains_key(hook_name)
    }

    /// Get the permission required for a specific hook
    pub fn get_hook_permission(hook_name: &str) -> Option<String> {
        Self::get_hook_definitions()
            .get(hook_name)
            .and_then(|def| def.required_perm)
            .map(|s| s.to_string())
    }

    /// Get hook definition for a specific hook
    pub fn get_hook_def(hook_name: &str) -> Option<HookDef> {
        Self::get_hook_definitions().get(hook_name).cloned()
    }
}

/// Hook validation errors
#[derive(Debug, thiserror::Error)]
pub enum HookValidationError {
    #[error("{0}")]
    InvalidManifest(String),

    #[error("Unknown hook '{0}' - not defined in host registry")]
    UnknownHook(String),

    #[error("Hook '{hook}' requires permission '{required}' but plugin does not have it")]
    MissingPermissionForHook { hook: String, required: String },

    #[error(
        "Plugin '{plugin_id}' attempted to register hook '{hook}' without required permission '{required}'"
    )]
    PluginSecurityViolation {
        plugin_id: String,
        hook: String,
        required: String,
    },
}

impl HookValidationError {
    /// Check if this is a security violation that should be logged as a warning
    pub fn is_security_violation(&self) -> bool {
        matches!(self, HookValidationError::PluginSecurityViolation { .. })
    }
}
