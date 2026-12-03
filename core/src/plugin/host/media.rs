//! Uploads for plugins that store files

use crate::media::{MediaDeletion, MediaUpload};
use crate::plugin::PluginHostState;
use crate::plugin::rustpress::plugin::media::{Host, HostMediaDeletion, HostMediaUpload};
use wasmtime::Result;
use wasmtime::component::Resource;

const MAX_HEADERS: usize = 20;
const MAX_TEXT_BYTES: usize = 8192;

fn check_length(text: &str) -> Result<()> {
    wasmtime::ensure!(text.len() <= MAX_TEXT_BYTES, "the value is too long");
    Ok(())
}

impl Host for PluginHostState {}

impl HostMediaUpload for PluginHostState {
    async fn name(&mut self, this: Resource<MediaUpload>) -> Result<String> {
        Ok(self.table.get(&this)?.name.clone())
    }

    async fn content_type(&mut self, this: Resource<MediaUpload>) -> Result<String> {
        Ok(self.table.get(&this)?.content_type.clone())
    }

    async fn size(&mut self, this: Resource<MediaUpload>) -> Result<u64> {
        Ok(self.table.get(&this)?.size)
    }

    async fn set_url(&mut self, this: Resource<MediaUpload>, url: String) -> Result<()> {
        check_length(&url)?;
        self.table.get_mut(&this)?.url = url;
        Ok(())
    }

    async fn set_header(
        &mut self,
        this: Resource<MediaUpload>,
        name: String,
        value: String,
    ) -> Result<()> {
        check_length(&name)?;
        check_length(&value)?;
        let upload = self.table.get_mut(&this)?;
        wasmtime::ensure!(upload.headers.len() < MAX_HEADERS, "too many headers");
        upload.headers.insert(name, value);
        Ok(())
    }

    async fn set_public_url(&mut self, this: Resource<MediaUpload>, url: String) -> Result<()> {
        check_length(&url)?;
        self.table.get_mut(&this)?.public_url = url;
        Ok(())
    }

    async fn drop(&mut self, this: Resource<MediaUpload>) -> Result<()> {
        self.table.delete(this)?;
        Ok(())
    }
}

impl HostMediaDeletion for PluginHostState {
    async fn name(&mut self, this: Resource<MediaDeletion>) -> Result<String> {
        Ok(self.table.get(&this)?.name.clone())
    }

    async fn set_url(&mut self, this: Resource<MediaDeletion>, url: String) -> Result<()> {
        check_length(&url)?;
        self.table.get_mut(&this)?.url = url;
        Ok(())
    }

    async fn set_header(
        &mut self,
        this: Resource<MediaDeletion>,
        name: String,
        value: String,
    ) -> Result<()> {
        check_length(&name)?;
        check_length(&value)?;
        let deletion = self.table.get_mut(&this)?;
        wasmtime::ensure!(deletion.headers.len() < MAX_HEADERS, "too many headers");
        deletion.headers.insert(name, value);
        Ok(())
    }

    async fn drop(&mut self, this: Resource<MediaDeletion>) -> Result<()> {
        self.table.delete(this)?;
        Ok(())
    }
}
