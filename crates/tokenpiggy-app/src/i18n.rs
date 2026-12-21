use tokenpiggy_core::{
    config::{DisplayMode, FullnessSource, PigLayout},
    model::{ProviderId, Vendor},
};

pub struct Strings {
    pub loading: &'static str,
    pub rate_short: &'static str,
    pub display: &'static str,
    pub pigs: &'static str,
    pub fullness_source: &'static str,
    pub providers: &'static str,
    pub launch: &'static str,
    pub refresh: &'static str,
    pub open_config: &'static str,
    pub open_logs: &'static str,
    pub reload: &'static str,
    pub about: &'static str,
    pub quit: &'static str,
    pub week: &'static str,
    pub reset: &'static str,
    pub stale: &'static str,
    pub unavailable: &'static str,
    pub auth_failed: &'static str,
    pub missing_key: &'static str,
    pub rate_limited: &'static str,
    pub invalid_response: &'static str,
    pub plan_sign_in: &'static str,
    pub plan_expired: &'static str,
    pub plan_rate_limited: &'static str,
    pub plan_offline: &'static str,
    pub experimental_plan: &'static str,
    pub five_hour: &'static str,
    pub left: &'static str,
    pub no_limits: &'static str,
    pub claude_hint: &'static str,
    modes: [&'static str; 6],
    sources: [&'static str; 3],
    layouts: [&'static str; 3],
    seconds: &'static str,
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

    #[cfg(test)]
    pub fn english() -> &'static Self {
        &EN
    }

    pub fn mode(&self, mode: DisplayMode) -> &'static str {
        self.modes[match mode {
            DisplayMode::FiveHour => 0,
            DisplayMode::Weekly => 1,
            DisplayMode::Rate => 2,
            DisplayMode::TodayTokens => 3,
            DisplayMode::TodayCost => 4,
            DisplayMode::None => 5,
        }]
    }

    pub fn layout(&self, layout: PigLayout, rotate_seconds: u64) -> String {
        match layout {
            PigLayout::One => self.layouts[0].to_owned(),
            PigLayout::Rotate => format!("{} ({rotate_seconds}{})", self.layouts[1], self.seconds),
            PigLayout::All => self.layouts[2].to_owned(),
        }
    }

    /// The vendor name with the color mark of its piggy bank.
    pub fn vendor(&self, vendor: Vendor) -> &'static str {
        match vendor {
            Vendor::Anthropic => "🟠 Claude",
            Vendor::OpenAI => "🟣 Codex",
            Vendor::Google => "🌈 Gemini",
        }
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

    /// Claude Plan reads Claude Code's sign-in rather than a TokenPiggy key,
    /// so its failures point at Claude Code instead.
    pub fn plan_status(&self, reason: &str) -> &'static str {
        match reason {
            "credentials missing" => self.plan_sign_in,
            "authentication failed" => self.plan_expired,
            "rate limited" => self.plan_rate_limited,
            _ => self.plan_offline,
        }
    }
}

static EN: Strings = Strings {
    loading: "Reading usage…",
    rate_short: "/m",
    display: "Number",
    pigs: "Piggy Banks",
    fullness_source: "Coin Basis",
    providers: "Providers",
    launch: "Launch at Login",
    refresh: "Refresh Now",
    open_config: "Open Config File",
    open_logs: "Open Logs Folder",
    reload: "Reload Config",
    about: "About TokenPiggy",
    quit: "Quit",
    week: "Weekly",
    reset: "resets",
    stale: "stale",
    unavailable: "Unavailable",
    auth_failed: "Authentication failed (check key)",
    missing_key: "Admin key missing",
    rate_limited: "Rate limited",
    invalid_response: "Invalid response",
    plan_sign_in: "Sign-in needed",
    plan_expired: "Token expired",
    plan_rate_limited: "Rate limited",
    plan_offline: "Connection failed",
    experimental_plan: "Claude Plan (experimental)",
    five_hour: "5-hour",
    left: "left",
    no_limits: "No subscription limits reported yet",
    claude_hint: "Turn on Providers › Claude Plan to see Claude limits",
    modes: [
        "5-Hour Left",
        "Weekly Left",
        "Rate",
        "Today’s Tokens",
        "Today’s Cost",
        "No Number",
    ],
    sources: ["Automatic", "Subscription Limits", "Daily Budget"],
    layouts: ["One (Closest to Limit)", "Take Turns", "All (Up to 3)"],
    seconds: "s",
};

static KO: Strings = Strings {
    loading: "사용량 읽는 중…",
    rate_short: "/분",
    display: "숫자 표시",
    pigs: "돼지 표시",
    fullness_source: "코인 기준",
    providers: "제공자",
    launch: "로그인 시 실행",
    refresh: "지금 새로고침",
    open_config: "설정 파일 열기",
    open_logs: "로그 폴더 열기",
    reload: "설정 다시 불러오기",
    about: "TokenPiggy 정보",
    quit: "종료",
    week: "주간",
    reset: "리셋",
    stale: "만료",
    unavailable: "사용할 수 없음",
    auth_failed: "인증 실패 (키 확인)",
    missing_key: "관리자 키 없음",
    rate_limited: "요청 한도 초과",
    invalid_response: "잘못된 응답",
    plan_sign_in: "로그인 필요",
    plan_expired: "토큰 만료",
    plan_rate_limited: "요청 제한",
    plan_offline: "연결 실패",
    experimental_plan: "Claude 구독 (실험적)",
    five_hour: "5시간",
    left: "남음",
    no_limits: "아직 확인된 구독 한도 없음",
    claude_hint: "Claude 한도는 제공자 › Claude 구독을 켜면 표시됨",
    modes: [
        "5시간 남은 양",
        "주간 남은 양",
        "속도",
        "오늘 토큰",
        "오늘 비용",
        "숫자 없음",
    ],
    sources: ["자동", "구독 한도", "일일 예산"],
    layouts: [
        "하나만 (가장 급한 것)",
        "번갈아 보기",
        "모두 표시 (최대 3개)",
    ],
    seconds: "초",
};
