# TokenPiggy

**한국어** | [English](README.en.md)

TokenPiggy는 Rust로 만든 macOS 12+ 메뉴 막대 앱이자 Windows 10/11 x64 시스템 트레이 앱입니다. 서비스마다 전용 돼지저금통이 있습니다. Claude는 주황색, Codex는 청보라색, Gemini는 무지개색입니다. 구독 한도나 하루 토큰 예산을 쓸수록 저금통 속 동전 더미가 줄어들고, 남은 양이 없으면 빈 저금통이 드러눕습니다. 저금통 옆 숫자는 기본적으로 5시간 한도의 남은 비율입니다. 메뉴에서 주간 한도, 속도, 오늘 토큰, 오늘 비용으로 바꾸거나 숫자를 숨길 수 있습니다. 기본 설정에서는 저금통 하나가 사용 중인 서비스를 몇 초마다 번갈아 보여줍니다(`rotate_seconds`, 기본값 5). 메뉴에서 한도에 가장 가까운 서비스만 표시하거나, 사용 중인 서비스를 최대 3개까지 모두 표시하도록 바꿀 수도 있습니다. 저금통을 클릭하면 5시간 한도와 주간 한도가 각각 얼마나 남았는지 볼 수 있습니다. Codex 한도는 로컬 세션 로그에서 읽습니다. Claude 한도를 보려면 Claude 구독 제공자를 켜야 합니다. 화면 언어는 시스템 언어에 따라 한국어 또는 영어로 표시됩니다.

## 설치

macOS 12 이상:

```sh
curl -fsSL https://raw.githubusercontent.com/haerang34/TokenPiggy/main/install.sh | bash
```

Windows 10/11 x64(PowerShell):

```powershell
irm https://raw.githubusercontent.com/haerang34/TokenPiggy/main/install.ps1 | iex
```

두 스크립트 모두 최신 [릴리스](https://github.com/haerang34/TokenPiggy/releases/latest)를 내려받아 현재 사용자 계정에 설치하고 앱을 실행합니다. 업데이트하려면 다시 실행하면 됩니다. 빌드가 공증되거나 코드 서명되어 있지 않으므로, 브라우저로 내려받은 패키지는 처음 열 때 보안 경고가 나타납니다. [macOS에서 공증되지 않은 빌드 열기](#macos에서-공증되지-않은-빌드-열기)를 참고하세요.

릴리스를 게시하려면 `Cargo.toml`과 `packaging/macos/Info.plist`의 버전을 설정한 뒤 `v0.1.2`처럼 버전과 일치하는 태그를 푸시합니다. 워크플로가 두 패키지를 빌드해 릴리스에 첨부합니다.

## 빌드 및 실행

stable Rust와 플랫폼별 네이티브 도구를 사용합니다. Windows에서는 MSVC C++ 빌드 도구와 Windows SDK를 설치하세요.

릴리스 프로필은 빌드 의존성의 심볼을 유지합니다. macOS 27과 구버전 Rust 툴체인에서 심볼이 제거된 절차적 매크로를 불러올 때 생기는 로더 문제를 피하기 위해서입니다. [Rust 이슈 #157750](https://github.com/rust-lang/rust/issues/157750)

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release -p tokenpiggy-app
```

macOS에서는 `packaging/macos/bundle.sh`를 실행해 `target/TokenPiggy.app`을 빌드합니다. Apple Silicon과 Intel을 함께 지원하려면 두 Rust 타깃을 설치한 뒤 `--universal`을 추가하세요. `--dmg`를 추가하면 TokenPiggy를 응용 프로그램 폴더로 끌어다 놓아 설치하는 디스크 이미지 `target/TokenPiggy.dmg`를 만듭니다. 앱을 열면 트레이가 시작됩니다.

번들은 기본적으로 ad-hoc 서명됩니다. 배포용으로 서명하려면 `TOKENPIGGY_CODESIGN_IDENTITY`를 Developer ID Application 인증서 ID로 설정하세요. 공증까지 하려면 `TOKENPIGGY_NOTARY_PROFILE`을 `notarytool store-credentials` 프로필로 설정하거나, `TOKENPIGGY_NOTARY_APPLE_ID`, `TOKENPIGGY_NOTARY_TEAM_ID`, `TOKENPIGGY_NOTARY_PASSWORD`(앱 암호)를 설정하세요. 저장소 시크릿 `MACOS_CERTIFICATE_P12`(base64), `MACOS_CERTIFICATE_PASSWORD`, `MACOS_SIGNING_IDENTITY`, `APPLE_ID`, `APPLE_TEAM_ID`, `APPLE_APP_PASSWORD`가 설정되어 있으면 릴리스 워크플로가 이 작업을 수행합니다.

### macOS에서 공증되지 않은 빌드 열기

Developer ID 서명과 공증이 없는 빌드를 내려받으면 처음 열 때 차단됩니다. `TokenPiggy.app`을 응용 프로그램 폴더로 옮기고 한 번 여세요. 그런 다음 시스템 설정 > 개인정보 보호 및 보안에서 TokenPiggy 메시지 옆의 '그래도 열기'를 선택하고 확인합니다. 또는 앱을 열기 전에 터미널에서 다운로드 격리 속성을 제거해도 됩니다.

```sh
xattr -dr com.apple.quarantine /Applications/TokenPiggy.app
```

Windows에서는 [Inno Setup 6](https://jrsoftware.org/isinfo.php)을 설치하고(`winget install JRSoftware.InnoSetup`) PowerShell로 `packaging/windows/installer.ps1`을 실행하세요. 관리자 권한이 필요 없는 사용자별 설치 프로그램 `target/TokenPiggy-Windows-x64-Setup.exe`가 빌드됩니다. 이 설치 프로그램은 시작 메뉴 바로 가기와 제거 프로그램을 추가하며, 제거 프로그램은 '로그인 시 실행' 항목도 함께 삭제합니다. 설치 프로그램은 서명되어 있지 않으므로 Windows SmartScreen이 확인을 요청할 수 있습니다. 이때 추가 정보 > 실행을 선택하세요.

Mac에서 Windows용 코드를 교차 검사하려면 `x86_64-pc-windows-msvc` Rust 타깃을 설치하고, `TOKENPIGGY_LLVM_ROOT`를 압축을 푼 macOS용 LLVM-MinGW 툴체인 경로로 설정하세요. 타입 검사에 필요한 C 컴파일러와 리소스 도구가 여기에 들어 있습니다. Windows 릴리스 워크플로는 네이티브 MSVC 툴체인으로 실행 파일을 링크하고 패키징합니다. [LLVM-MinGW 릴리스](https://github.com/mstorsjo/llvm-mingw/releases)

```sh
PATH="$TOKENPIGGY_LLVM_ROOT/bin:$PATH" \
  CC_x86_64_pc_windows_msvc="$TOKENPIGGY_LLVM_ROOT/bin/x86_64-w64-mingw32-clang" \
  AR_x86_64_pc_windows_msvc="$TOKENPIGGY_LLVM_ROOT/bin/llvm-lib" \
  cargo check -p tokenpiggy-app --target x86_64-pc-windows-msvc
```

`cargo run -p icongen`은 트레이 PNG, 1024px 앱 아이콘, 다중 해상도 ICO와 ICNS를 다시 생성합니다. 생성기는 다섯 단계의 동전 높이로 서 있는 돼지, 오류 상태 변형, 텅 비어 지친 자세를 만들고, 돼지가 아이콘을 가득 채우도록 잘라냅니다. macOS 프레임은 22포인트입니다. 프레임은 검은색 마스크이며 앱이 서비스별 색을 입힙니다. ICNS를 직접 기록하므로 어느 플랫폼에서나 같은 결과가 나옵니다. 결과는 macOS의 `iconutil -c iconset`으로 확인할 수 있습니다.

## 설정 및 데이터

TokenPiggy는 트레이를 처음 실행할 때 `config.toml`을 만듭니다. 메뉴에서 이 파일을 다시 불러올 수 있고, 저금통 옆 숫자, 표시할 저금통 수, 코인 기준, 제공자 사용 여부, 로그인 시 실행을 바꿀 수 있습니다.

기본적으로 남은 양은 활성 구독 한도와 하루 200만 토큰 예산 중 더 많이 소진된 쪽을 기준으로 합니다. '구독 한도'를 선택하면 활성 한도를 우선하고 한도가 없을 때 예산을 사용하며, '일일 예산'을 선택하면 예산만 사용합니다. 예산을 바꾸려면 `config.toml`에서 `daily_budget_tokens`를 설정하고, 사용하지 않으려면 `0`으로 설정하세요.

| 플랫폼 | 설정 | 캐시 |
| --- | --- | --- |
| macOS | `~/Library/Application Support/tokenpiggy/config.toml` | `~/Library/Caches/tokenpiggy/state.json` |
| Windows | `%APPDATA%\tokenpiggy\config.toml` | `%LOCALAPPDATA%\tokenpiggy\state.json` |

Claude Code, Codex CLI, Gemini CLI는 기본으로 켜져 있습니다. TokenPiggy는 설정된 Claude와 Codex 세션 디렉터리, 그리고 Gemini의 기존 `session-*.json` 채팅 파일을 읽습니다. JSONL 세션을 사용하는 Gemini CLI 버전은 아직 지원하지 않으며, 별도 파서가 필요합니다. 앱은 5초마다 로컬 파일을 확인하고, 일간 및 월간 합계는 로컬 달력을 기준으로 계산합니다. 최근 7일은 오늘과 그 이전 6일(로컬 달력 기준)을 포함합니다. 합계는 설정된 조회 기간 안의 데이터로 제한됩니다. 캐시에는 수집 당시 시간대를 기준으로 한 로컬 일별 집계가 저장됩니다. 시간대를 바꾼 뒤 앱을 종료한 상태에서 캐시를 삭제하면 새 시간대로 일별 합계를 다시 만듭니다.

조직 API는 직접 켜야 사용할 수 있습니다. 터미널에서 키를 설정한 뒤 메뉴나 설정 파일에서 해당 제공자를 켜세요.

```text
tokenpiggy auth set anthropic
tokenpiggy auth set openai
tokenpiggy auth clear anthropic
tokenpiggy auth clear openai
```

키는 입력할 때 화면에 표시되지 않으며 OS 자격 증명 저장소에 저장됩니다. 환경 변수 `TOKENPIGGY_ANTHROPIC_ADMIN_KEY`와 `TOKENPIGGY_OPENAI_ADMIN_KEY`가 있으면 그 값을 우선 사용합니다. `claude_plan`은 직접 켜야 하는 실험적 기능이며 기존 Claude Code OAuth 세션을 사용합니다. Anthropic이 엔드포인트를 변경하거나 세션이 만료되면 사용할 수 없게 될 수 있습니다.

조직 API의 집계 구간은 늦게 반영되거나 나중에 수정될 수 있습니다. 이 데이터는 사용량 합계에 포함되지만, 5분 속도는 타임스탬프가 있는 로컬 이벤트로 계산합니다. API 집계 구간은 시작 시각이 속한 로컬 날짜에 반영되므로, UTC 기준 일별 비용 구간이 로컬 자정에 걸칠 수 있습니다. API가 보고한 비용은 해당 구간의 추정치를 대체합니다. 로컬 사용량과 API 비용이 보고되지 않은 구간은 짧은 컨텍스트를 가정한 모델 표준 요금으로 계산하며, 일치하는 가격이 없는 모델도 토큰 합계에는 포함됩니다. `config.toml`의 가격 재정의는 내장 가격보다 우선합니다. 로컬 소스와 조직 소스를 함께 켜면 둘을 더하므로 합계에 중복된 활동이 포함될 수 있습니다.

`tokenpiggy dump`는 트레이를 열거나 캐시를 갱신하지 않고 새로운 로컬 전용 스냅샷을 JSON으로 출력하는 진단 명령입니다. 스냅샷에는 남은 양 정보(소진율, 단계, 결정 기준)가 포함되며, 캐시 읽기와 추론 출력은 따로 표시됩니다. 화면의 토큰 합계에는 설정을 켠 경우에만 캐시 읽기가 포함되고, 추론 출력은 이미 출력 토큰에 포함되어 있습니다. TokenPiggy는 로그에서 사용량 메타데이터만 추출하며 텔레메트리를 수집하지 않습니다.

별도의 설정, 캐시, 로그, 인스턴스 잠금으로 테스트하려면 `TOKENPIGGY_STATE_DIR`을 절대 경로 디렉터리로 설정하세요. 로컬 제공자의 로그 경로에는 기존 규칙이 그대로 적용됩니다.
