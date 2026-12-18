use tokenpig_core::{
    config::{DisplayMode, FullnessSource},
    model::{ProviderId, Vendor},
};

pub struct Strings {
    pub today: &'static str,
    pub month: &'static str,
    pub no_data: &'static str,
    pub loading: &'static str,
    pub rate_unit: &'static str,
    #[cfg(target_os = "macos")]
    pub rate_short: &'static str,
    pub display: &'static str,
    pub remaining: &'static str,
    pub fullness_source: &'static str,
    pub limit_basis_suffix: &'static str,
    pub providers: &'static str,
    pub launch: &'static str,
    pub refresh: &'static str,
    pub open_config: &'static str,
    pub open_logs: &'static str,
    pub reload: &'static str,
    pub about: &'static str,
    pub quit: &'static str,
    pub cache_read: &'static str,
    pub cache_write: &'static str,
    pub reasoning: &'static str,
    pub limit: &'static str,
    pub week: &'static str,
    pub reset: &'static str,
    pub stale: &'static str,
    pub unavailable: &'static str,
    pub auth_failed: &'static str,
    pub missing_key: &'static str,
    pub rate_limited: &'static str,
    pub invalid_response: &'static str,
    pub experimental_plan: &'static str,
    modes: [&'static str; 5],
    sources: [&'static str; 3],
}

impl Strings {
    pub fn system() -> &'static Self {
        let locale = sys_locale::get_locale().unwrap_or_default();
        if locale.split(['-', '_']).next() == Some("ko") {
            &KO
        } else {
            &EN
        }
    }

    pub fn mode(&self, mode: DisplayMode) -> &'static str {
        self.modes[match mode {
            DisplayMode::Rate => 0,
            DisplayMode::TodayTokens => 1,
            DisplayMode::TodayCost => 2,
            DisplayMode::Remaining => 3,
            DisplayMode::None => 4,
        }]
    }

    pub fn fullness_option(&self, source: FullnessSource, selected: FullnessSource) -> String {
        let label = self.sources[match source {
            FullnessSource::Auto => 0,
            FullnessSource::Limits => 1,
            FullnessSource::Budget => 2,
        }];
        let mark = if source == selected { '●' } else { '○' };
        format!("{mark} {label}")
    }

    pub fn vendor(&self, vendor: Vendor) -> &'static str {
        match vendor {
            Vendor::Anthropic => "Claude",
            Vendor::OpenAI => "ChatGPT / OpenAI",
            Vendor::Google => "Gemini",
        }
    }

    pub fn provider(&self, provider: ProviderId) -> &'static str {
        match provider {
            ProviderId::ClaudeCode => "Claude Code",
            ProviderId::Codex => "Codex",
            ProviderId::GeminiCli => "Gemini CLI",
            ProviderId::AnthropicApi => "Anthropic API",
            ProviderId::OpenAiApi => "OpenAI API",
            ProviderId::ClaudePlan => self.experimental_plan,
        }
    }

    pub fn status(&self, reason: &str) -> &'static str {
        match reason {
            "authentication failed" => self.auth_failed,
            "credentials missing" => self.missing_key,
            "rate limited" => self.rate_limited,
            "invalid response" => self.invalid_response,
            _ => self.unavailable,
        }
    }
}

static EN: Strings = Strings {
    today: "Today",
    month: "This month",
    no_data: "No data",
    loading: "Reading usage…",
    rate_unit: "tok/min",
    #[cfg(target_os = "macos")]
    rate_short: "/m",
    display: "Display",
    remaining: "Remaining",
    fullness_source: "Fullness Source",
    limit_basis_suffix: "",
    providers: "Providers",
    launch: "Launch at Login",
    refresh: "Refresh Now",
    open_config: "Open Config File",
    open_logs: "Open Logs Folder",
    reload: "Reload Config",
    about: "About TokenPig",
    quit: "Quit",
    cache_read: "Cache read",
    cache_write: "Cache write",
    reasoning: "Reasoning",
    limit: "limit",
    week: "Weekly",
    reset: "resets",
    stale: "stale",
    unavailable: "Unavailable",
    auth_failed: "Authentication failed (check key)",
    missing_key: "Admin key missing",
    rate_limited: "Rate limited",
    invalid_response: "Invalid response",
    experimental_plan: "Claude Plan (experimental)",
    modes: [
        "Rate",
        "Today’s Tokens",
        "Today’s Cost",
        "Remaining",
        "Icon Only",
    ],
    sources: ["Automatic", "Subscription Limits", "Daily Budget"],
};

static KO: Strings = Strings {
    today: "오늘",
    month: "이번 달",
    no_data: "데이터 없음",
    loading: "사용량 읽는 중…",
    rate_unit: "토큰/분",
    #[cfg(target_os = "macos")]
    rate_short: "/분",
    display: "표시 형식",
    remaining: "남은 양",
    fullness_source: "몸무게 기준",
    limit_basis_suffix: " 기준",
    providers: "제공자",
    launch: "로그인 시 실행",
    refresh: "지금 새로고침",
    open_config: "설정 파일 열기",
    open_logs: "로그 폴더 열기",
    reload: "설정 다시 불러오기",
    about: "TokenPig 정보",
    quit: "종료",
    cache_read: "캐시 읽기",
    cache_write: "캐시 쓰기",
    reasoning: "추론",
    limit: "한도",
    week: "주간",
    reset: "리셋",
    stale: "만료",
    unavailable: "사용할 수 없음",
    auth_failed: "인증 실패 (키 확인)",
    missing_key: "관리자 키 없음",
    rate_limited: "요청 한도 초과",
    invalid_response: "잘못된 응답",
    experimental_plan: "Claude 구독 (실험적)",
    modes: ["속도", "오늘 토큰", "오늘 비용", "남은 양", "아이콘만"],
    sources: ["자동", "구독 한도", "일일 예산"],
};
