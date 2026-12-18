use crate::model::{CostBuckets, ProviderId, RateLimit, UsageEvent};
use anyhow::Result;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use std::time::Duration;

pub const LOCAL_INTERVAL: Duration = Duration::from_secs(5);
pub const API_INTERVAL: Duration = Duration::from_secs(300);

#[async_trait]
pub trait Provider: Send {
    fn id(&self) -> ProviderId;
    fn min_interval(&self) -> Duration;
    async fn poll(&mut self, since: DateTime<Utc>) -> Result<PollResult>;

    fn checkpoint(&self) -> Option<serde_json::Value> {
        None
    }

    fn restore_checkpoint(&mut self, _checkpoint: serde_json::Value) -> Result<()> {
        Ok(())
    }
}

#[derive(Debug, Default)]
pub struct PollResult {
    pub events: Vec<UsageEvent>,
    pub limits: Vec<RateLimit>,
    pub api_cost_usd: Option<CostBuckets>,
    pub plan_type: Option<String>,
}

#[derive(Debug, Clone, Copy, thiserror::Error)]
pub enum PollError {
    #[error("credentials missing")]
    MissingCredentials,
    #[error("authentication failed")]
    Authentication,
    #[error("rate limited")]
    RateLimited,
    #[error("service unavailable")]
    Unavailable,
    #[error("invalid response")]
    InvalidResponse,
}
