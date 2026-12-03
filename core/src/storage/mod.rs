//! Storage for uploaded files on this server

pub mod local_storage;
pub mod storage_trait;

pub use local_storage::*;
pub use storage_trait::*;
