//! Host-side implementations for plugin interfaces

pub mod ai;
pub mod http;
pub mod logger;
pub mod login;
pub mod media;
pub mod metrics;
pub mod permissions;
pub mod posts;
pub mod settings;

use crate::plugin::PluginHostState;
use crate::plugin::rustpress::plugin::types::{Error, Host};

impl Host for PluginHostState {}

pub fn error(code: &str, message: impl Into<String>) -> Error {
    Error {
        code: code.to_string(),
        message: message.into(),
    }
}
