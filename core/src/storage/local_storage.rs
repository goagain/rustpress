use crate::storage::{StorageBackend, StorageResult, StoredFile};
use async_trait::async_trait;
use std::path::PathBuf;

/// Stores files in a directory, which is served under /uploads
pub struct LocalStorage {
    directory: PathBuf,
}

impl LocalStorage {
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        Self {
            directory: directory.into(),
        }
    }

    pub async fn ensure_directory(&self) -> StorageResult<()> {
        tokio::fs::create_dir_all(&self.directory).await?;
        Ok(())
    }
}

#[async_trait]
impl StorageBackend for LocalStorage {
    async fn write_file(&self, name: &str, data: &[u8]) -> StorageResult<()> {
        self.ensure_directory().await?;
        tokio::fs::write(self.directory.join(name), data).await?;
        Ok(())
    }

    async fn read_file(&self, name: &str) -> StorageResult<Vec<u8>> {
        Ok(tokio::fs::read(self.directory.join(name)).await?)
    }

    async fn delete_file(&self, name: &str) -> StorageResult<()> {
        Ok(tokio::fs::remove_file(self.directory.join(name)).await?)
    }

    async fn list_files(&self) -> StorageResult<Vec<StoredFile>> {
        let mut files = Vec::new();
        let mut entries = tokio::fs::read_dir(&self.directory).await?;
        while let Some(entry) = entries.next_entry().await? {
            let metadata = entry.metadata().await?;
            if let (true, Ok(name)) = (metadata.is_file(), entry.file_name().into_string()) {
                files.push(StoredFile {
                    name,
                    size: metadata.len(),
                    modified: metadata.modified()?,
                });
            }
        }
        Ok(files)
    }
}
