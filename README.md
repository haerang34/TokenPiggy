# TokenPiggy

**한국어** | [English](README.en.md)

TokenPiggy는 Claude, Codex, Gemini의 사용량을 돼지저금통으로 보여 주는 macOS 메뉴 막대 및 Windows 시스템 트레이 앱입니다. 구독 한도나 일일 토큰 예산을 쓸수록 저금통의 동전이 줄어듭니다.

기본적으로 사용 중인 서비스를 번갈아 보여 주고, 저금통 옆에 5시간 한도가 얼마나 남았는지 퍼센트로 표시합니다. 저금통을 클릭하면 5시간 한도와 주간 한도를 확인할 수 있습니다. Codex 한도는 로컬 세션 로그에서 읽습니다. Claude 한도를 보려면 **제공자 → Claude 구독 (실험적)** 항목을 켜세요.

## 설치

macOS 12 이상

```sh
curl -fsSL https://raw.githubusercontent.com/haerang34/TokenPiggy/main/install.sh | bash
```

Windows 10/11 x64 (PowerShell)

```powershell
irm https://raw.githubusercontent.com/haerang34/TokenPiggy/main/install.ps1 | iex
```

두 스크립트 모두 최신 [릴리스](https://github.com/haerang34/TokenPiggy/releases/latest)를 내려받아 현재 사용자 계정에 설치하고 앱을 실행합니다. 업데이트할 때는 같은 명령을 다시 실행하세요.

Windows SmartScreen이 서명되지 않은 설치 프로그램을 차단하면 **추가 정보 → 실행**을 선택하세요. macOS에서 내려받은 앱이 차단되면 [macOS에서 공증되지 않은 빌드 열기](#macos에서-공증되지-않은-빌드-열기)를 참고하세요.

### macOS에서 공증되지 않은 빌드 열기

`TokenPiggy.app`을 응용 프로그램 폴더로 옮기고 한 번 열어 보세요. 차단되면 **시스템 설정 → 개인정보 보호 및 보안**에서 TokenPiggy 메시지 옆의 **그래도 열기**를 선택하고 확인하세요. 터미널에서 다운로드 격리 속성을 제거한 뒤 앱을 열어도 됩니다.

```sh
xattr -dr com.apple.quarantine /Applications/TokenPiggy.app
```

## 설정 및 데이터

앱을 처음 실행하면 `config.toml`이 만들어집니다. 메뉴의 **숫자 표시**와 **돼지 표시**에서 저금통 옆에 표시할 값과 표시할 저금통 수를 바꿀 수 있습니다. 파일을 직접 편집한 뒤에는 **설정 다시 불러오기**를 선택하세요.

**코인 기준 → 자동**은 현재 구독 한도와 하루 200만 토큰 예산 중 더 많이 소진한 쪽을 기준으로 동전 수를 정합니다. **구독 한도**는 확인된 한도가 없을 때만 예산을 사용하고, **일일 예산**은 항상 예산을 기준으로 삼습니다. `config.toml`의 `daily_budget_tokens`로 예산을 바꿀 수 있습니다. 예산을 끄려면 `0`으로 설정하세요.

| 플랫폼 | 설정 | 캐시 |
| --- | --- | --- |
| macOS | `~/Library/Application Support/tokenpiggy/config.toml` | `~/Library/Caches/tokenpiggy/state.json` |
| Windows | `%APPDATA%\tokenpiggy\config.toml` | `%LOCALAPPDATA%\tokenpiggy\state.json` |

### 데이터 출처와 개인정보

Claude Code, Codex CLI, Gemini CLI는 기본으로 켜져 있습니다. Gemini CLI는 기존 `session-*.json` 채팅 파일을 지원합니다. JSONL 세션은 아직 지원하지 않습니다. TokenPiggy는 로컬 로그에서 사용량 메타데이터만 추출하며 텔레메트리를 수집하지 않습니다.

`claude_plan`은 기존 Claude Code OAuth 세션을 사용합니다. 조직 API를 쓰려면 터미널에서 관리자 키를 등록한 뒤 메뉴의 **제공자** 또는 설정 파일에서 해당 API를 켜세요. 아래 명령으로 키를 등록하거나 삭제할 수 있습니다.

```text
tokenpiggy auth set anthropic
tokenpiggy auth set openai
tokenpiggy auth clear anthropic
tokenpiggy auth clear openai
```

입력한 키는 화면에 표시되지 않으며 OS의 자격 증명 저장소에 저장됩니다. 환경 변수 `TOKENPIGGY_ANTHROPIC_ADMIN_KEY`와 `TOKENPIGGY_OPENAI_ADMIN_KEY`가 설정되어 있으면 해당 값을 우선 사용합니다. 로컬 로그와 조직 API를 함께 사용하면 같은 사용량이 두 번 집계될 수 있습니다.

`tokenpiggy dump`는 앱을 열거나 캐시를 갱신하지 않고 로컬 사용량 스냅샷을 JSON으로 출력합니다.

## 소스에서 빌드

stable Rust가 필요합니다. Windows에서는 MSVC C++ 빌드 도구와 Windows SDK도 설치하세요.

```sh
cargo build --release -p tokenpiggy-app
```

- macOS 앱 번들은 `packaging/macos/bundle.sh`로 빌드합니다. 결과는 `target/TokenPiggy.app`에 생성됩니다.
- Windows 설치 프로그램을 만들려면 [Inno Setup 6](https://jrsoftware.org/isinfo.php)을 설치하고(`winget install JRSoftware.InnoSetup`) PowerShell에서 `packaging/windows/installer.ps1`을 실행하세요. 결과는 `target/TokenPiggy-Windows-x64-Setup.exe`에 생성됩니다.
