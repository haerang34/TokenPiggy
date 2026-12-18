use crate::fullness::Fullness;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderId {
    ClaudeCode,
    Codex,
    GeminiCli,
    AnthropicApi,
    #[serde(rename = "openai_api")]
    OpenAiApi,
    ClaudePlan,
}

impl ProviderId {
    pub const ALL: [Self; 6] = [
        Self::ClaudeCode,
        Self::Codex,
        Self::GeminiCli,
        Self::AnthropicApi,
        Self::OpenAiApi,
        Self::ClaudePlan,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude_code",
            Self::Codex => "codex",
            Self::GeminiCli => "gemini_cli",
            Self::AnthropicApi => "anthropic_api",
            Self::OpenAiApi => "openai_api",
            Self::ClaudePlan => "claude_plan",
        }
    }

    pub const fn vendor(self) -> Vendor {
        match self {
            Self::ClaudeCode | Self::AnthropicApi | Self::ClaudePlan => Vendor::Anthropic,
            Self::Codex | Self::OpenAiApi => Vendor::OpenAI,
            Self::GeminiCli => Vendor::Google,
        }
    }

    pub const fn is_local(self) -> bool {
        matches!(self, Self::ClaudeCode | Self::Codex | Self::GeminiCli)
    }
}

impl fmt::Display for ProviderId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Vendor {
    Anthropic,
    #[serde(rename = "openai")]
    OpenAI,
    Google,
}

impl Vendor {
    pub const ALL: [Self; 3] = [Self::Anthropic, Self::OpenAI, Self::Google];
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageEvent {
    pub ts: DateTime<Utc>,
    pub provider: ProviderId,
    pub model: String,
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    #[serde(default)]
    pub reasoning_output: u64,
    pub cost_usd: Option<f64>,
}

impl UsageEvent {
    pub fn tokens(&self, count_cache_reads: bool) -> u64 {
        self.input
            .saturating_add(self.output)
            .saturating_add(self.cache_write)
            .saturating_add(if count_cache_reads {
                self.cache_read
            } else {
                0
            })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RateLimit {
    pub label: String,
    pub used_percent: f64,
    pub window_minutes: u32,
    pub resets_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderStatus {
    Ok,
    Disabled,
    NoData,
    Error(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CostBucket {
    pub ts: DateTime<Utc>,
    pub usd: f64,
}

pub type CostBuckets = Vec<CostBucket>;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Totals {
    pub tokens: u64,
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub reasoning_output: u64,
    pub cost_usd: Option<f64>,
    pub estimated_cost: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelSummary {
    pub model: String,
    pub tokens: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProviderSummary {
    pub id: ProviderId,
    pub status: ProviderStatus,
    pub limits: Vec<RateLimit>,
    pub plan_type: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VendorSummary {
    pub vendor: Vendor,
    /// Tokens per minute from this vendor's local events over the last five minutes.
    #[serde(default)]
    pub rate_tokens_per_min: f64,
    pub today: Totals,
    pub this_month: Totals,
    pub top_models: Vec<ModelSummary>,
    pub providers: Vec<ProviderSummary>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub rate_tokens_per_min: f64,
    pub today: Totals,
    pub last_7d: Totals,
    pub this_month: Totals,
    pub by_vendor: Vec<VendorSummary>,
    #[serde(default)]
    pub fullness: Fullness,
    pub updated_at: DateTime<Utc>,
}
