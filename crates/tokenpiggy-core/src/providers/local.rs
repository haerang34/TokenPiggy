use crate::provider::PollResult;
use anyhow::{anyhow, Result};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub(super) struct LocalState<T>(Arc<Mutex<T>>);

impl<T: Default> Default for LocalState<T> {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(T::default())))
    }
}

impl<T: Serialize + DeserializeOwned + Send + 'static> LocalState<T> {
    pub(super) async fn poll(
        &self,
        scan: impl FnOnce(&mut T) -> PollResult + Send + 'static,
    ) -> Result<PollResult> {
        let state = Arc::clone(&self.0);
        tokio::task::spawn_blocking(move || {
            let mut state = state.lock().map_err(|_| anyhow!("local scan failed"))?;
            Ok(scan(&mut state))
        })
        .await
        .map_err(|_| anyhow!("local scan failed"))?
    }

    pub(super) fn checkpoint(&self) -> Option<Value> {
        self.0
            .lock()
            .ok()
            .and_then(|state| serde_json::to_value(&*state).ok())
    }

    pub(super) fn restore(&mut self, value: Value) -> Result<()> {
        self.0 = Arc::new(Mutex::new(
            serde_json::from_value(value).map_err(|_| anyhow!("invalid local checkpoint"))?,
        ));
        Ok(())
    }
}

pub(super) fn paths(root: &Path, pattern: &str) -> Vec<PathBuf> {
    let Some(root) = root.to_str() else {
        tracing::warn!("local log root is not UTF-8");
        return Vec::new();
    };
    let pattern = format!("{}/{pattern}", glob::Pattern::escape(root));
    match glob::glob(&pattern) {
        Ok(entries) => entries
            .filter_map(|entry| match entry {
                Ok(path) => Some(path),
                Err(_) => {
                    tracing::warn!("local log directory could not be read");
                    None
                }
            })
            .collect(),
        Err(_) => {
            tracing::warn!("local log path pattern is invalid");
            Vec::new()
        }
    }
}

// FNV-1a is stable across executable upgrades, so persisted keys remain valid.
pub(super) fn fingerprint(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
    })
}
