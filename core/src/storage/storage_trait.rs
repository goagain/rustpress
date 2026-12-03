use async_trait::async_trait;
use std::error::Error;
use std::time::SystemTime;

pub type StorageResult<T> = Result<T, Box<dyn Error + Send + Sync>>;

pub struct StoredFile {
    pub name: String,
    pub size: u64,
    pub modified: SystemTime,
}

/// Storage on this server. Plugins can store files elsewhere, see `media.rs`.
#[async_trait]
pub trait StorageBackend: Send + Sync {
    async fn write_file(&self, name: &str, data: &[u8]) -> StorageResult<()>;

    async fn read_file(&self, name: &str) -> StorageResult<Vec<u8>>;

    async fn delete_file(&self, name: &str) -> StorageResult<()>;

    async fn list_files(&self) -> StorageResult<Vec<StoredFile>>;
}
