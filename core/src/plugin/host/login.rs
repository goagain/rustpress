//! Data for plugins that people sign in with

use crate::login::{LoginCallback, LoginStart};
use crate::plugin::PluginHostState;
use crate::plugin::rustpress::plugin::login::{Host, HostLoginCallback, HostLoginStart};
use wasmtime::Result;
use wasmtime::component::Resource;

const MAX_TEXT_BYTES: usize = 8192;

fn check_length(text: &str) -> Result<()> {
    wasmtime::ensure!(text.len() <= MAX_TEXT_BYTES, "the value is too long");
    Ok(())
}

impl Host for PluginHostState {}

impl HostLoginStart for PluginHostState {
    async fn redirect_uri(&mut self, this: Resource<LoginStart>) -> Result<String> {
        Ok(self.table.get(&this)?.redirect_uri.clone())
    }

    async fn state(&mut self, this: Resource<LoginStart>) -> Result<String> {
        Ok(self.table.get(&this)?.state.clone())
    }

    async fn nonce(&mut self, this: Resource<LoginStart>) -> Result<String> {
        Ok(self.table.get(&this)?.nonce.clone())
    }

    async fn code_challenge(&mut self, this: Resource<LoginStart>) -> Result<String> {
        Ok(self.table.get(&this)?.code_challenge.clone())
    }

    async fn set_url(&mut self, this: Resource<LoginStart>, url: String) -> Result<()> {
        check_length(&url)?;
        self.table.get_mut(&this)?.url = url;
        Ok(())
    }

    async fn drop(&mut self, this: Resource<LoginStart>) -> Result<()> {
        self.table.delete(this)?;
        Ok(())
    }
}

impl HostLoginCallback for PluginHostState {
    async fn code(&mut self, this: Resource<LoginCallback>) -> Result<String> {
        Ok(self.table.get(&this)?.code.clone())
    }

    async fn redirect_uri(&mut self, this: Resource<LoginCallback>) -> Result<String> {
        Ok(self.table.get(&this)?.redirect_uri.clone())
    }

    async fn nonce(&mut self, this: Resource<LoginCallback>) -> Result<String> {
        Ok(self.table.get(&this)?.nonce.clone())
    }

    async fn code_verifier(&mut self, this: Resource<LoginCallback>) -> Result<String> {
        Ok(self.table.get(&this)?.code_verifier.clone())
    }

    async fn set_subject(&mut self, this: Resource<LoginCallback>, subject: String) -> Result<()> {
        check_length(&subject)?;
        self.table.get_mut(&this)?.account.subject = subject;
        Ok(())
    }

    async fn set_email(
        &mut self,
        this: Resource<LoginCallback>,
        email: String,
        verified: bool,
    ) -> Result<()> {
        check_length(&email)?;
        let account = &mut self.table.get_mut(&this)?.account;
        account.email = email;
        account.email_verified = verified;
        Ok(())
    }

    async fn set_name(&mut self, this: Resource<LoginCallback>, name: String) -> Result<()> {
        check_length(&name)?;
        self.table.get_mut(&this)?.account.name = name;
        Ok(())
    }

    async fn drop(&mut self, this: Resource<LoginCallback>) -> Result<()> {
        self.table.delete(this)?;
        Ok(())
    }
}
