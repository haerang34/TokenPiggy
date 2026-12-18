use crate::model::ProviderId;
use anyhow::{anyhow, Result};
use keyring::{Entry, Error};
use std::env;

fn credential_env(id: ProviderId) -> Result<&'static str> {
    match id {
        ProviderId::AnthropicApi => Ok("TOKENPIGGY_ANTHROPIC_ADMIN_KEY"),
        ProviderId::OpenAiApi => Ok("TOKENPIGGY_OPENAI_ADMIN_KEY"),
        _ => Err(anyhow!("provider has no TokenPiggy admin credential")),
    }
}

fn entry(id: ProviderId) -> Result<Entry> {
    credential_env(id)?;
    Entry::new("tokenpiggy", id.as_str()).map_err(|_| anyhow!("credential store unavailable"))
}

pub fn get(id: ProviderId) -> Result<Option<String>> {
    if let Ok(key) = env::var(credential_env(id)?) {
        if !key.trim().is_empty() {
            return Ok(Some(key));
        }
    }
    match entry(id)?.get_password() {
        Ok(key) => Ok(Some(key)),
        Err(Error::NoEntry) => Ok(None),
        Err(_) => Err(anyhow!("could not read credential")),
    }
}

pub fn set(id: ProviderId, key: &str) -> Result<()> {
    anyhow::ensure!(!key.trim().is_empty(), "credential cannot be empty");
    entry(id)?
        .set_password(key)
        .map_err(|_| anyhow!("could not save credential"))
}

pub fn clear(id: ProviderId) -> Result<()> {
    match entry(id)?.delete_credential() {
        Ok(()) | Err(Error::NoEntry) => Ok(()),
        Err(_) => Err(anyhow!("could not clear credential")),
    }
}
