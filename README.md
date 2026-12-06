# cheongso (청소)

디렉터리에 놓인 파일을 자동으로 정리해 주는 PC 프로그램 (macOS / Windows).

- 디렉터리 리스트 · 프리셋
- 파일 최신화(최신 버전만 유지) · 중복 파일 제거 · 파일 자동 분류 · 일괄 처리

현재 단계: 디렉터리 리스트와 프리셋 관리([PRD-0002](docs/prds/0002-directory-list-and-presets.md)), 디렉터리 내용 보기([PRD-0007](docs/prds/0007-directory-browser.md)), 중복 파일 제거([PRD-0004](docs/prds/0004-duplicate-removal.md)), 파일 최신화([PRD-0003](docs/prds/0003-file-version-cleanup.md)), 자동 분류([PRD-0005](docs/prds/0005-auto-classification.md)), 여러 디렉터리 일괄 처리([PRD-0006](docs/prds/0006-batch-processing.md))와 실행 이력·되돌리기까지 구현했습니다.

## 사전 요구사항

| 도구                                | 버전                                                                  |
| ----------------------------------- | --------------------------------------------------------------------- |
| Node.js                             | 24 이상 (`.nvmrc`)                                                    |
| Rust ([rustup](https://rustup.rs/)) | `rust-toolchain.toml`에 고정된 버전이 자동 설치됨                     |
| macOS                               | Xcode Command Line Tools                                              |
| Windows                             | WebView2, MSVC 빌드 도구 (빌드와 테스트는 CI에서 확인, 화면은 미확인) |

`cargo`가 `PATH`에 있어야 합니다. rustup 설치 후 셸에서 `cargo -V`가 동작하는지 확인하세요.

## 실행

```sh
npm install
npm run tauri dev
```

## 명령

| 명령                  | 내용                                                   |
| --------------------- | ------------------------------------------------------ |
| `npm run tauri dev`   | 개발 모드로 앱 실행                                    |
| `npm run tauri build` | 설치 파일 생성 (`src-tauri/target/release/bundle/`)    |
| `npm run lint`        | UI(tsc, ESLint, Prettier) + Rust(rustfmt, clippy) 검사 |
| `npm run format`      | UI + Rust 코드 포맷                                    |
| `npm test`            | UI(Vitest) + Rust(`cargo test`) 테스트                 |

## 구조

```
src/                      React UI
src-tauri/src/            Tauri 진입점과 커맨드 (얇은 계층)
src-tauri/crates/core/    파일 정리 로직 (Tauri 비의존)
docs/                     PRD · 설계 · 와이어프레임
```

파일 정리 로직은 `cheongso-core` 크레이트에 두고, Tauri 커맨드는 이를 호출만 합니다.

## 문서

- [문서 체계와 작업 프로세스](docs/README.md)
- [PRD 목록](docs/prds/README.md)
