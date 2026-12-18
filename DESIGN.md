# TokenCat — 설계 문서

RunCat처럼 메뉴바(macOS)/시스템 트레이(Windows)에서 고양이가 달리는 앱.
고양이 속도 = **최근 LLM 토큰 사용 속도**. 클릭하면 Claude / ChatGPT(OpenAI) / Gemini 사용량 상세가 메뉴로 보인다.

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
tokencat/
├── Cargo.toml                 # [workspace]
├── crates/
│   ├── tokencat-core/         # 순수 로직, UI 의존성 없음, 테스트 대부분 여기
│   │   ├── src/model.rs       # UsageEvent, ProviderId, Snapshot, RateLimit
│   │   ├── src/provider.rs    # Provider 트레이트
│   │   ├── src/providers/     # claude_code.rs codex.rs gemini_cli.rs anthropic_api.rs openai_api.rs claude_plan.rs
│   │   ├── src/tail.rs        # 증분 파일 리더 (파일별 offset/inode 추적)
│   │   ├── src/store.rs       # 메모리 이벤트 저장 + 집계 + 디스크 캐시
│   │   ├── src/pricing.rs     # 모델별 단가 테이블 (비용 추정)
│   │   ├── src/config.rs      # config.toml 로드/저장
│   │   ├── src/secrets.rs     # keyring 래퍼
│   │   └── tests/fixtures/    # 각 provider 샘플 로그
│   └── tokencat-app/          # 트레이 UI 바이너리 (bin name: tokencat)
│       ├── src/main.rs
│       ├── src/tray.rs        # 아이콘/메뉴 구성
│       ├── src/animator.rs    # 프레임 타이밍
│       ├── src/icons.rs       # include_bytes! 로 PNG 프레임 로드
│       ├── src/cli.rs         # `tokencat auth set openai` 등 서브커맨드
│       ├── build.rs           # Windows: exe 아이콘/manifest 임베드
│       └── assets/
├── tools/icongen/             # 픽셀아트 프레임 생성기 (Rust bin, 결정적 출력)
├── packaging/
│   ├── macos/Info.plist       # LSUIElement=true
│   ├── macos/bundle.sh        # .app 번들 + (선택) dmg
│   └── windows/               # wix 또는 단순 zip 스크립트
└── .github/workflows/release.yml  # macOS universal + Windows x64 빌드
```

### 2.2 핵심 타입 (`tokencat-core`)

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
    pub rate_tokens_per_min: f64,     // 최근 5분 이동평균 → 고양이 속도
    pub today: Totals, pub last_7d: Totals, pub this_month: Totals,
    pub by_vendor: Vec<VendorSummary>,   // 각 vendor: today/month 토큰, 비용, 상위 모델 3개, limits, 상태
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
  `interval_ms = clamp(200 / (1 + log2(1 + rate/1000)), 40, 200)`; rate == 0(5분간 사용 없음)이면 고양이는 **앉아 있는 정지 프레임**(sleep 프레임)으로 바꾸고 타이머 중지(CPU 0%).
- 의존성: `tray-icon`, `muda`(tray-icon 재노출), `tao`, `tokio`, `reqwest`(rustls, json), `serde`/`serde_json`, `toml`, `chrono`, `glob`, `dirs`, `keyring`, `image`(PNG 디코드), `tracing` + `tracing-appender`(파일 로그), `anyhow`/`thiserror`, `async-trait`, `opener`(설정 파일 열기), `auto-launch`(로그인 시 실행), Windows `embed-resource` 또는 `winresource`.

### 2.5 설정 (`config.toml`)
위치: `dirs::config_dir()/tokencat/config.toml` (mac: `~/Library/Application Support/tokencat/`, win: `%APPDATA%\tokencat\`). 없으면 기본값으로 생성.
```toml
display = "rate"        # 메뉴바 텍스트: "rate"(12.3k/m) | "today_tokens" | "today_cost" | "none"
count_cache_reads = false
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
- **API 키는 config에 저장하지 않는다.** `keyring` (service `tokencat`, user = provider id). 우선순위: 환경변수(`TOKENCAT_ANTHROPIC_ADMIN_KEY`, `TOKENCAT_OPENAI_ADMIN_KEY`) > keyring.
- 키 입력: `tokencat auth set anthropic` / `tokencat auth set openai` (stdin에서 echo 없이 읽기, `rpassword`), `tokencat auth clear <p>`. 인자 없이 실행하면 트레이 앱.
- config 파일 변경은 메뉴 "Reload Config"로 반영 (파일 watcher 불필요).

### 2.6 가격표 (`pricing.rs`)
- `assets/pricing.toml` 을 `include_str!`. 모델명 **최장 prefix 매칭**. 매칭 실패 → 비용 `None`, UI에 "~" 없이 토큰만.
- 각 항목에 `source`, `updated` 주석. 정확성을 보장할 수 없으므로 메뉴에서 로컬 추정치는 `≈$4.21` 로 표시(실비용은 `$4.21`).
- 사용자 `pricing_overrides` 가 우선.

### 2.7 디스크 캐시
- `dirs::cache_dir()/tokencat/state.json`: tail offset + 일별 집계(provider×model×day). 재시작 시 전체 재파싱을 피함. 손상되면 삭제 후 재스캔.

---

## 3. UI

### 3.1 트레이 아이콘
- 고양이 달리기 5프레임 + 앉은(idle) 1프레임 + 에러 표시 1프레임(작은 "!" 배지).
- macOS: 18pt 기준 **템플릿 이미지**(검정+알파, `set_icon_as_template(true)`)로 다크/라이트 자동 대응. @2x(36px 높이) 해상도 사용. `set_title` 로 아이콘 옆 텍스트(`12.3k/m`).
- Windows: 16/20/24/32px 중 DPI에 맞는 크기, 라이트/다크 2세트(흰 고양이/검은 고양이). 작업표시줄 테마는 레지스트리 `HKCU\...\Themes\Personalize\SystemUsesLightTheme` 으로 판단. 텍스트 대신 **툴팁**에 요약(`TokenCat — 12.3k tok/min · 오늘 1.2M`).
- 아이콘 디코드는 시작 시 1회, 프레임별 `tray_icon::Icon` 캐시.

### 3.2 메뉴 (클릭 시)
```
TokenCat — 12.3k tok/min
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
표시 형식 ▸  (●속도 ○오늘 토큰 ○오늘 비용 ○아이콘만)
Providers ▸  (체크박스: 각 provider on/off)
☐ 로그인 시 실행
지금 새로고침
설정 파일 열기
로그 폴더 열기
설정 다시 불러오기
─────────────
TokenCat 정보 (버전)
종료
```
- 숫자 포맷: `1.2k`, `3.4M`, `1.1B`. 금액 소수 2자리.
- 메뉴 항목은 매 스냅샷마다 `set_text` 로 갱신(메뉴 재생성 금지 — 열려 있는 메뉴가 닫히는 문제 방지). 동적 행 개수는 vendor당 모델 행 3개 고정 슬롯 + 숨김 처리.
- 에러 provider는 회색 텍스트 `OpenAI API — 인증 실패 (키 확인)`.
- UI 문자열은 `i18n.rs` 에 en/ko 두 벌, 시스템 로케일(`sys-locale`)로 선택.

---

## 4. 아이콘/에셋

- `tools/icongen`: 코드로 픽셀아트 고양이 프레임을 그려 PNG 출력(결정적, 리포에 결과물 커밋). 32×32 그리드 원본 → 정수 배율로 18/36/16/20/24/32/48px 생성. 
  - 출력: `crates/tokencat-app/assets/tray/mac/cat_{0..4}@2x.png`, `cat_idle@2x.png`, `cat_error@2x.png` (템플릿용 검정), `tray/win/{light,dark}/cat_{0..4}_{16,20,24,32}.png` 등.
- 앱 아이콘(1024px, Dock/파인더/exe/설치파일용): 동일 고양이의 컬러 버전. `.icns`(iconutil) / `.ico`(멀티 사이즈) 생성까지 스크립트화.
- 실제 달리는 느낌이 나게: 다리 위치 사이클 + 몸통 1px 상하 바운스 + 꼬리.

---

## 5. 빌드 & 배포

- `cargo build --release -p tokencat-app` 두 OS 모두 통과해야 함. Windows 바이너리는 `#![cfg_attr(windows, windows_subsystem = "windows")]` (단, `auth` 서브커맨드 실행 시 `AttachConsole(ATTACH_PARENT_PROCESS)`로 콘솔 출력).
- macOS: `packaging/macos/bundle.sh` → `target/TokenCat.app` (Info.plist `LSUIElement=true`, `CFBundleIdentifier=dev.tokencat.app`), universal2(`lipo`) 옵션. 코드서명은 선택(환경변수 있을 때만).
- Windows: 단일 exe + zip. (MSI는 v2)
- 단일 인스턴스 보장: 락 파일(`fs4` 또는 `single-instance` 크레이트).
- CI: GitHub Actions — `macos-latest`, `windows-latest` 에서 `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test`, release 빌드 아티팩트 업로드.

---

## 6. 테스트

- `tokencat-core` 단위 테스트: 각 provider 파서에 fixture JSONL/JSON (정상, 중복, 깨진 줄, 잘린 마지막 줄, null info), tail 증분/회전, 집계(자정 경계, 타임존), 가격 prefix 매칭, rate 계산.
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
