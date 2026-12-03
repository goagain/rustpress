use async_trait::async_trait;
use std::error::Error;

pub type StorageResult<T> = Result<T, Box<dyn Error + Send + Sync>>;

/// Storage on this server. Plugins can store files elsewhere, see `media.rs`.
#[async_trait]
pub trait StorageBackend: Send + Sync {
    async fn write_file(&self, name: &str, data: &[u8]) -> StorageResult<()>;

    async fn read_file(&self, name: &str) -> StorageResult<Vec<u8>>;

    /// Names and sizes of all files
    async fn list_files(&self) -> StorageResult<Vec<(String, u64)>>;
}
