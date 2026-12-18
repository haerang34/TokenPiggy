# TokenPig — 설계 문서

메뉴바(macOS)/시스템 트레이(Windows)에서 **돼지저금통 돼지**가 달리는 앱.
- 달리는 속도 = **최근 LLM 토큰 사용 속도**
- 몸집 = **남은 양**. 토큰을 쓸수록 돼지가 홀쭉해지고, 한도가 리셋되거나 자정이 지나면 다시 통통해진다 (§3.0)
- 클릭하면 Claude / ChatGPT(OpenAI) / Gemini 사용량 상세가 메뉴로 보인다.

> 이름 변경: 초기 이름 TokenCat → **TokenPig** (같은 이름의 기존 프로젝트가 있음). crates.io/GitHub에 `tokenpig` 없음 확인(2026-12-18). 달리기 방식은 RunCat에서 착안.

- 언어: Rust (stable, edition 2021)
- 대상: macOS 12+ (Apple Silicon/Intel), Windows 10/11 (x64)
- 단일 코드베이스, 플랫폼별 차이는 `cfg(target_os)`로 최소화

---

## 1. 데이터 소스 (Provider)

사용량은 두 종류로 수집한다. **로컬 로그**는 키 없이 즉시 동작(기본 ON), **조직 API**는 Admin 키가 있을 때만(기본 OFF).

| ID | 서비스 | 방식 | 인증 | 기본값 |
|---|---|---|---|---|
| `claude_code` | Claude (Claude Code CLI) | 로컬 JSONL 파싱 | 없음 | ON |
| `codex` | OpenAI (Codex CLI) | 로컬 JSONL 파싱 + 구독 rate limit | 없음 | ON |
| `gemini_cli` | Gemini (Gemini CLI) | 로컬 세션 JSON 파싱 | 없음 | ON (디렉터리 있을 때) |
| `anthropic_api` | Claude API (조직) | Admin Usage/Cost API | `sk-ant-admin...` | OFF |
| `openai_api` | OpenAI API (조직) | Admin Usage/Costs API | OpenAI Admin key | OFF |
| `claude_plan` | Claude 구독 한도(5시간/주간) | 비공식 OAuth usage 엔드포인트 | Claude Code OAuth 토큰 | OFF (실험적) |

Gemini API 키 사용량은 공개 usage API가 없음(Cloud Monitoring 필요) → v1 범위 밖, `Provider` 트레이트로 추후 추가 가능하게만 둔다.

### 1.1 `claude_code` — 로컬 로그
- 경로: `$CLAUDE_CONFIG_DIR/projects/**/*.jsonl` (콤마 구분 다중 허용), 없으면 `~/.claude/projects` 와 `~/.config/claude/projects` 둘 다.
- 한 줄 = JSON. `type == "assistant"` 이고 `message.usage` 가 있는 줄만 사용. 실제 예시(이 머신에서 확인):
  ```json
  {"type":"assistant","timestamp":"2026-12-18T07:43:05.988Z","requestId":"req_...",
   "message":{"id":"msg_...","model":"claude-opus-5-5",
     "usage":{"input_tokens":2,"cache_creation_input_tokens":15265,"cache_read_input_tokens":20461,"output_tokens":221,
              "cache_creation":{"ephemeral_1h_input_tokens":15265,"ephemeral_5m_input_tokens":0}}}}
  ```
- **중복 제거**: 같은 응답이 여러 줄로 기록되므로 키 `message.id + ":" + requestId` 로 dedupe (둘 중 하나 없으면 줄 해시).
- 매핑: input=`input_tokens`, output=`output_tokens`, cache_read=`cache_read_input_tokens`, cache_write=`cache_creation_input_tokens`.
- 모델 `<synthetic>` 은 무시.

### 1.2 `codex` — 로컬 로그 + 구독 한도
- 경로: `$CODEX_HOME/sessions/YYYY/MM/DD/rollout-*.jsonl` (기본 `~/.codex`).
- 모델: 같은 파일의 `{"type":"turn_context","payload":{"model":"..."}}` 최신 값을 이후 이벤트에 적용.
- 토큰: `{"type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{...},"total_token_usage":{...}},"rate_limits":{...}}}`
  - `info` 가 null일 수 있음 → 스킵.
  - **`last_token_usage` 를 이벤트 1건으로 사용.** 단, 같은 `total_token_usage.total_tokens` 가 반복되면(중복 이벤트) 스킵.
  - 필드: `input_tokens`(cached 포함), `cached_input_tokens`, `cache_write_input_tokens`, `output_tokens`, `reasoning_output_tokens`. → input = input_tokens − cached_input_tokens, cache_read = cached_input_tokens, output = output_tokens (reasoning은 output에 포함된 것으로 간주, 별도 표시만).
- **구독 한도**: 가장 최근 `rate_limits` 를 보관.
  ```json
  "rate_limits":{"primary":{"used_percent":0.0,"window_minutes":300,"resets_at":1796922794},
                 "secondary":{"used_percent":0.0,"window_minutes":10080,"resets_at":1797509594},"plan_type":"plus"}
  ```
  메뉴에 "5h 한도 12% (리셋 14:30)", "주간 한도 3%" 로 표시. `resets_at` 이 지났으면 0%로 간주하고 "(stale)" 표기.

### 1.3 `gemini_cli` — 로컬 세션
- 경로: `~/.gemini/tmp/*/chats/session-*.json` (그리고 `*/logs.json` 은 무시).
- 메시지 배열 중 `type == "gemini"` 항목의 `tokens: {input, output, cached, thoughts, tool, total}`, `model`, `timestamp` 사용.
- 포맷이 버전마다 바뀔 수 있으므로 **관대한 파싱**(필드 없으면 스킵, 파싱 실패 파일은 로그만 남기고 무시). 이 머신에는 Gemini CLI 데이터가 없으니 픽스처 기반 테스트로 검증.

### 1.4 `anthropic_api` — Admin API
- `GET https://api.anthropic.com/v1/organizations/usage_report/messages?starting_at=<RFC3339>&ending_at=<RFC3339>&bucket_width=1h&group_by[]=model`
  - 헤더: `x-api-key: <admin key>`, `anthropic-version: 2023-06-01`
  - 응답 `data[].{starting_at, results[].{model, uncached_input_tokens, cache_read_input_tokens, cache_creation.{ephemeral_5m_input_tokens, ephemeral_1h_input_tokens}, output_tokens}}`, 페이지네이션 `has_more`/`next_page` → `page=` 파라미터.
- 비용: `GET /v1/organizations/cost_report?starting_at=...&bucket_width=1d` → `data[].results[].amount` (USD **센트** 단위 decimal 문자열) 합산.
- 폴링 주기 최소 5분 (API 자체가 수 분 지연됨).

### 1.5 `openai_api` — Admin API
- `GET https://api.openai.com/v1/organization/usage/completions?start_time=<unix>&bucket_width=1h&group_by=model&limit=...`
  - 헤더 `Authorization: Bearer <admin key>`
  - `data[].results[].{model, input_tokens, input_cached_tokens, output_tokens, num_model_requests}`, `has_more`/`next_page` → `page=`.
- 비용: `GET /v1/organization/costs?start_time=<unix>&bucket_width=1d` → `data[].results[].amount.value` (USD) 합산.
- 폴링 주기 최소 5분.

### 1.6 `claude_plan` — (실험적, 기본 OFF)
- `GET https://api.anthropic.com/api/oauth/usage`, 헤더 `Authorization: Bearer <accessToken>`, `anthropic-beta: oauth-2025-04-20`.
- 토큰: macOS Keychain 항목 `Claude Code-credentials` (generic password, JSON의 `claudeAiOauth.accessToken`), 그 외 OS는 `~/.claude/.credentials.json`.
- 응답 `five_hour.{utilization, resets_at}`, `seven_day.{...}` → codex 한도와 동일한 UI로 표시.
- 비공식이므로 실패 시 조용히 비활성 상태 표시("unavailable"), 앱이 죽으면 안 됨. 토큰은 절대 로그에 남기지 않는다.

---

## 2. 아키텍처

### 2.1 Cargo 워크스페이스

```
./
├── Cargo.toml                 # [workspace]
├── crates/
│   ├── tokenpig-core/         # 순수 로직, UI 의존성 없음, 테스트 대부분 여기
│   │   ├── src/model.rs       # UsageEvent, ProviderId, Snapshot, RateLimit
│   │   ├── src/provider.rs    # Provider 트레이트
│   │   ├── src/providers/     # claude_code.rs codex.rs gemini_cli.rs anthropic_api.rs openai_api.rs claude_plan.rs
│   │   ├── src/tail.rs        # 증분 파일 리더 (파일별 offset/inode 추적)
│   │   ├── src/store.rs       # 메모리 이벤트 저장 + 집계 + 디스크 캐시
│   │   ├── src/fullness.rs    # 소진율, 몸집 단계, 한도/예산 기준
│   │   ├── src/pricing.rs     # 모델별 단가 테이블 (비용 추정)
│   │   ├── src/config.rs      # config.toml 로드/저장
│   │   ├── src/secrets.rs     # keyring 래퍼
│   │   └── tests/fixtures/    # 각 provider 샘플 로그
│   └── tokenpig-app/          # 트레이 UI 바이너리 (bin name: tokenpig)
│       ├── src/main.rs
│       ├── src/tray.rs        # 아이콘/메뉴 구성
│       ├── src/animator.rs    # 프레임 타이밍
│       ├── src/icons.rs       # include_bytes! 로 PNG 프레임 로드
│       ├── src/cli.rs         # `tokenpig auth set openai` 등 서브커맨드
│       ├── build.rs           # Windows: exe 아이콘/manifest 임베드
│       └── assets/
├── tools/icongen/             # 픽셀아트 프레임 생성기 (Rust bin, 결정적 출력)
├── packaging/
│   ├── macos/Info.plist       # LSUIElement=true
│   ├── macos/bundle.sh        # .app 번들 + (선택) dmg
│   └── windows/               # wix 또는 단순 zip 스크립트
└── .github/workflows/release.yml  # macOS universal + Windows x64 빌드
```

### 2.2 핵심 타입 (`tokenpig-core`)

```rust
pub enum ProviderId { ClaudeCode, Codex, GeminiCli, AnthropicApi, OpenAiApi, ClaudePlan }
pub enum Vendor { Anthropic, OpenAI, Google }   // 메뉴 그룹핑 단위 ("Claude", "ChatGPT/OpenAI", "Gemini")

pub struct UsageEvent {
    pub ts: DateTime<Utc>,
    pub provider: ProviderId,
    pub model: String,
    pub input: u64, pub output: u64, pub cache_read: u64, pub cache_write: u64,
    pub cost_usd: Option<f64>,      // API가 준 실비용; 없으면 pricing으로 추정
}

pub struct RateLimit { pub label: String, pub used_percent: f64, pub window_minutes: u32, pub resets_at: Option<DateTime<Utc>> }

pub enum ProviderStatus { Ok, Disabled, NoData, Error(String) }

#[async_trait]
pub trait Provider: Send {
    fn id(&self) -> ProviderId;
    fn min_interval(&self) -> Duration;              // 로컬 5s, API 300s
    /// 마지막 호출 이후 새 이벤트만 반환 (증분). 첫 호출은 lookback(기본 30일) 전체.
    async fn poll(&mut self, since: DateTime<Utc>) -> Result<PollResult>;
}
pub struct PollResult { pub events: Vec<UsageEvent>, pub limits: Vec<RateLimit>, pub api_cost_usd: Option<CostBuckets> }

pub struct Snapshot {                 // UI로 보내는 불변 스냅샷
    pub rate_tokens_per_min: f64,     // 최근 5분 이동평균 → 돼지 속도
    pub today: Totals, pub last_7d: Totals, pub this_month: Totals,
    pub by_vendor: Vec<VendorSummary>,   // 각 vendor: today/month 토큰, 비용, 상위 모델 3개, limits, 상태
    pub fullness: Fullness,            // 소진율, 몸집 단계, 기준 (§3.0)
    pub updated_at: DateTime<Utc>,
}
```

- "오늘" = 로컬 타임존 자정 기준 (`chrono::Local`).
- 토큰 합계 표시에 cache_read 포함 여부는 설정 `count_cache_reads` (기본 false — 캐시 읽기는 숫자를 부풀리므로 별도 표기).

### 2.3 증분 파일 읽기 (`tail.rs`)
- 파일별 `(path → {len_read, mtime, file_id})` 상태. 매 폴링마다 glob → 새 파일/커진 파일만 마지막 offset부터 읽음, 끝이 개행이 아닌 마지막 줄은 다음에 다시 읽음.
- 파일이 줄어들었거나 file_id 변경 → 처음부터.
- lookback 밖(mtime < now-30d) 파일은 아예 열지 않음.
- 첫 스캔은 수천 파일 가능 → `spawn_blocking` + rayon 없이도 충분하나 UI 블로킹 금지.
- dedupe 키 집합은 메모리 HashSet, 30일 지난 키는 주기적으로 정리.

### 2.4 런타임 & 스레딩
```
main thread: tao EventLoop (macOS 필수) ── tray-icon + muda
     ▲ EventLoopProxy<UserEvent::Snapshot(Arc<Snapshot>)>
     │
worker thread: tokio multi-thread runtime
     ├─ 각 Provider 별 task: interval(min_interval) → poll → mpsc → Store
     └─ Store task: 이벤트 집계 → 1초 debounce 후 Snapshot 생성 → proxy.send_event
```
- 애니메이션: 메인 루프에서 `ControlFlow::WaitUntil(next_frame_at)`. 프레임 간격
  `interval_ms = clamp(300 / (1 + log2(1 + rate/1000)), 80, 300)`; rate == 0(5분간 사용 없음)이면 단계별 **정지 프레임**으로 바꾸고 타이머를 중지한다 (§3.0).
- 의존성: `tray-icon`, `muda`(tray-icon 재노출), `tao`, `tokio`, `reqwest`(rustls, json), `serde`/`serde_json`, `toml`, `chrono`, `glob`, `dirs`, `keyring`, `image`(PNG 디코드), `tracing` + `tracing-appender`(파일 로그), `anyhow`/`thiserror`, `async-trait`, `opener`(설정 파일 열기), `auto-launch`(로그인 시 실행), Windows `embed-resource` 또는 `winresource`.

### 2.5 설정 (`config.toml`)
위치: `dirs::config_dir()/tokenpig/config.toml` (mac: `~/Library/Application Support/tokenpig/`, win: `%APPDATA%\tokenpig\`). 없으면 기본값으로 생성.
```toml
display = "rate"        # 메뉴바 텍스트: "rate"(12.3k/m) | "today_tokens" | "today_cost" | "remaining" | "none"
count_cache_reads = false
fullness_source = "auto"
daily_budget_tokens = 2000000
lookback_days = 30
launch_at_login = false
theme = "auto"          # Windows 아이콘: auto|light|dark

[providers.claude_code]  enabled = true
[providers.codex]        enabled = true
[providers.gemini_cli]   enabled = true
[providers.anthropic_api] enabled = false   # 키는 keyring에
[providers.openai_api]    enabled = false
[providers.claude_plan]   enabled = false

[pricing_overrides]      # "model-prefix" = { input=, output=, cache_read=, cache_write= }  (USD / 1M tokens)
```
- **API 키는 config에 저장하지 않는다.** `keyring` (service `tokenpig`, user = provider id). 우선순위: 환경변수(`TOKENPIG_ANTHROPIC_ADMIN_KEY`, `TOKENPIG_OPENAI_ADMIN_KEY`) > keyring.
- 키 입력: `tokenpig auth set anthropic` / `tokenpig auth set openai` (stdin에서 echo 없이 읽기, `rpassword`), `tokenpig auth clear <p>`. 인자 없이 실행하면 트레이 앱.
- config 파일 변경은 메뉴 "Reload Config"로 반영 (파일 watcher 불필요).

### 2.6 가격표 (`pricing.rs`)
- `assets/pricing.toml` 을 `include_str!`. 모델명 **최장 prefix 매칭**. 매칭 실패 → 비용 `None`, UI에 "~" 없이 토큰만.
- 각 항목에 `source`, `updated` 주석. 정확성을 보장할 수 없으므로 메뉴에서 로컬 추정치는 `≈$4.21` 로 표시(실비용은 `$4.21`).
- 사용자 `pricing_overrides` 가 우선.

### 2.7 디스크 캐시
- `dirs::cache_dir()/tokenpig/state.json`: tail offset + 일별 집계(provider×model×day). 재시작 시 전체 재파싱을 피함. 손상되면 삭제 후 재스캔.

---

## 3. UI

### 3.0 돼지 몸집 (fullness) — 핵심 컨셉
돼지저금통 메타포: 돼지 몸집 = 아직 남아 있는 양. **소진율 `r` (0.0~1.0+)** 이 클수록 홀쭉.

**r 계산** (`tokenpig-core/src/fullness.rs`, 순수 함수 + 단위 테스트):
```
r_limits = max(limit.used_percent / 100)   // Snapshot의 모든 provider limits 중, stale(resets_at 지남) 제외
r_budget = today.tokens / daily_budget_tokens   // daily_budget_tokens == 0 이면 미사용
r = match fullness_source {
      Auto   => max(r_limits, r_budget),   // 기본값
      Limits => r_limits (없으면 r_budget로 폴백),
      Budget => r_budget,
    }
```
- `today.tokens` 는 메뉴의 "오늘" 합계와 같은 값(`count_cache_reads` 설정 따름).
- 어느 값이 r을 결정했는지(`driver`: 예 `Codex 5h 한도`, `Claude 주간 한도`, `일일 예산`)도 함께 반환 → 메뉴/툴팁 표시용.
- Snapshot에 `fullness: Fullness { ratio, stage, driver }` 추가.

**단계 (stage)** — 프레임 세트 선택:
| stage | r 범위 | 모습 |
|---|---|---|
| 0 | < 0.20 | 빵빵한 돼지 (몸통 최대, 배가 둥글게 처짐) |
| 1 | 0.20–0.40 | 통통 |
| 2 | 0.40–0.60 | 보통 |
| 3 | 0.60–0.80 | 마름 |
| 4 | 0.80–1.00 | 홀쭉 (갈비뼈 라인 1px, 다리 가늘게) |
| 5 | ≥ 1.00 | 탈진: 홀쭉한 돼지가 엎어져 있음 (달리지 않음, 정지 프레임) |
- 깜빡임 방지 히스테리시스: 단계를 **내릴 때(살이 찔 때)** 경계보다 0.03 아래로 내려가야 전환. (리셋 직후엔 바로 크게 떨어지므로 문제 없음)
- 단계 경계가 바뀔 때 별도 전환 애니메이션은 없음(v1).

**애니메이션 조합**: 달리기 속도(§2.4)는 그대로, 프레임 세트만 stage별로 교체.
- rate > 0 && stage < 5 → `pig_s{stage}_run_{0..3}` 순환
- rate == 0 && stage < 5 → `pig_s{stage}_idle` (서 있는/앉은 정지 프레임, 타이머 중지)
- stage == 5 → `pig_exhausted` (정지)
- provider 에러 && stage < 5 → 현재 stage idle 프레임 + "!" 배지 (`pig_s{stage}_error`)

**설정 추가** (`config.toml`):
```toml
fullness_source = "auto"        # auto | limits | budget
daily_budget_tokens = 2000000   # 0 = 예산 미사용
```
메뉴 "몸무게 기준 ▸ (●자동 ○구독 한도 ○일일 예산)" 라디오 추가. 예산 값은 설정 파일에서 편집.

**메뉴/툴팁 헤더**:
- 메뉴 첫 줄: `TokenPig — 12.3k tok/min`, 둘째 줄: `🐷 남은 양 50% · Codex 5h 한도 기준 (리셋 21:45)` (예산 기준이면 `오늘 1.0M / 2.0M`)
- Windows 툴팁: `TokenPig — 12.3k tok/min · 남은 양 50%`
- 메뉴바 텍스트 표시 형식에 `"remaining"`(남은 %) 옵션 추가.

### 3.1 트레이 아이콘
- 돼지 프레임 세트: 5 stage × (달리기 4 + idle 1 + error 1) + stage 5의 `pig_exhausted` 1장 = 총 31장/스타일. (§3.0)
- 실루엣이 16px에서도 돼지로 읽혀야 함: 들창코(콧구멍 2px 점), 삼각 귀, 돌돌 말린 꼬리. 몸통 폭/높이 차이가 stage 0↔4에서 한눈에 보일 것(stage 0 몸통 높이 ≈ stage 4의 2배).
- 캔버스는 모든 stage 동일 크기(정사각형), 발 위치(바닥선) 고정 → 단계 전환 시 아이콘이 튀지 않게.
- macOS는 시작 시 36×36px PNG를 18×18pt **템플릿 NSImage**(검정+알파, @2x)로 디코드하고 캐시한다. 메인 스레드에서 `tray-icon`의 `ns_status_item()`으로 얻은 버튼의 이미지를 교체한다. `set_title`로 아이콘 옆 텍스트(`12.3k/m`)를 갱신한다.
- Windows: 16/20/24/32px 중 DPI에 맞는 크기, 라이트/다크 2세트(검은 돼지/흰 돼지). 작업표시줄 테마는 레지스트리 `HKCU\...\Themes\Personalize\SystemUsesLightTheme` 으로 판단. 텍스트 대신 **툴팁**에 요약(`TokenPig — 12.3k tok/min · 남은 양 50%`).
- Windows는 시작 시 모든 프레임을 디코드하고 `HICON`을 생성한다. `tray_icon::Icon`을 캐시해 프레임 교체 시 핸들을 재사용한다.

### 3.2 메뉴 (클릭 시)
```
TokenPig — 12.3k tok/min
🐷 남은 양 50% · Codex 5h 한도 기준 (리셋 21:45)
─────────────
Claude                       오늘 842k · ≈$3.10
   이번 달 18.2M · ≈$61.40
   claude-opus-5-5   612k
   claude-sonnet-…   230k
   한도 5h 34% (리셋 18:00) · 주간 12%      ← claude_plan 켜졌을 때
ChatGPT / OpenAI             오늘 120k · ≈$0.40
   …
   Codex 5h 한도 0% · 주간 0% (plus)
Gemini                       데이터 없음
─────────────
표시 형식 ▸  (●속도 ○오늘 토큰 ○오늘 비용 ○남은 양 ○아이콘만)
몸무게 기준 ▸ (●자동 ○구독 한도 ○일일 예산)
Providers ▸  (체크박스: 각 provider on/off)
☐ 로그인 시 실행
지금 새로고침
설정 파일 열기
로그 폴더 열기
설정 다시 불러오기
─────────────
TokenPig 정보 (버전)
종료
```
- 숫자 포맷: `1.2k`, `3.4M`, `1.1B`. 금액 소수 2자리.
- 메뉴 항목은 매 스냅샷마다 `set_text` 로 갱신(메뉴 재생성 금지 — 열려 있는 메뉴가 닫히는 문제 방지). 동적 행 개수는 vendor당 모델 행 3개 고정 슬롯 + 숨김 처리.
- 에러 provider는 회색 텍스트 `OpenAI API — 인증 실패 (키 확인)`.
- UI 문자열은 `i18n.rs` 에 en/ko 두 벌, 시스템 로케일(`sys-locale`)로 선택.

---

## 4. 아이콘/에셋

- `tools/icongen`: 코드로 픽셀아트 돼지 프레임을 그려 PNG 출력(결정적, 리포에 결과물 커밋). 원본 그리드 → 정수 배율로 18/36/16/20/24/32/48px 생성. 몸통은 stage별 파라미터(폭, 높이, 배 처짐)로 생성해 같은 코드에서 6단계가 나오게.
  - 출력: `crates/tokenpig-app/assets/tray/mac/pig_s{0..4}_{run_0..3,idle,error}@2x.png`, `pig_exhausted@2x.png` (템플릿용 검정), `tray/win/{light,dark}/…_{16,20,24,32}.png`.
  - 기존 `cat_*` 에셋은 삭제.
- 앱 아이콘(1024px): 분홍 돼지저금통 컬러 버전(등에 동전 투입구, 동전 하나가 들어가는 모습). `.icns` / `.ico` 생성.
- 달리는 느낌: 짧은 다리 4프레임 사이클 + 몸통 1px 바운스 + 꼬리 흔들림. 홀쭉할수록 다리가 길어 보이게(몸통이 위로 줄어듦).

---

## 5. 빌드 & 배포

- `cargo build --release -p tokenpig-app` 두 OS 모두 통과해야 함. Windows 바이너리는 `#![cfg_attr(windows, windows_subsystem = "windows")]` (단, `auth` 서브커맨드 실행 시 `AttachConsole(ATTACH_PARENT_PROCESS)`로 콘솔 출력).
- macOS: `packaging/macos/bundle.sh` → `target/TokenPig.app` (Info.plist `LSUIElement=true`, `CFBundleIdentifier=dev.tokenpig.app`), universal2(`lipo`) 옵션. 코드서명은 선택(환경변수 있을 때만).
- Windows: 단일 exe + zip. (MSI는 v2)
- 단일 인스턴스 보장: 락 파일(`fs4` 또는 `single-instance` 크레이트).
- CI: GitHub Actions — `macos-latest`, `windows-latest` 에서 `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test`, release 빌드 아티팩트 업로드.

---

## 6. 테스트

- `tokenpig-core` 단위 테스트: 각 provider 파서에 fixture JSONL/JSON (정상, 중복, 깨진 줄, 잘린 마지막 줄, null info), tail 증분/회전, 집계(자정 경계, 타임존), 가격 prefix 매칭, rate 계산.
- API provider: `wiremock`으로 페이지네이션/401/429 응답 테스트. 429/5xx는 지수 백오프(최대 30분).
- 앱 크레이트: 포맷 함수, 애니메이션 간격 함수 단위 테스트. 트레이 자체는 수동 확인.

## 7. 보안/프라이버시
- 로컬 로그에서 **토큰 수/모델/타임스탬프만** 추출, 프롬프트 내용은 메모리에도 보관하지 않음(파싱 후 즉시 drop).
- 키/OAuth 토큰은 로그·에러 메시지·캐시 파일에 절대 기록 금지.
- 네트워크는 위 API 엔드포인트 외 호출 없음(텔레메트리 없음).

## 8. 마일스톤
1. core: 모델/tail/claude_code/codex 파서 + 테스트
2. app: 트레이 + 애니메이션 + 메뉴 (로컬 provider만으로 동작)
3. icongen + 에셋
4. gemini_cli, anthropic_api, openai_api, claude_plan
5. 설정/키 CLI/로그인 시 실행/단일 인스턴스
6. 패키징 + CI
