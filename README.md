![Tauri 2](https://img.shields.io/badge/Tauri-2-24C8D8?logo=tauri&logoColor=white)
![Rust 1.100](https://img.shields.io/badge/Rust-1.100-000000?logo=rust&logoColor=white)
![React 19](https://img.shields.io/badge/React-19-61DAFB?logo=react&logoColor=black)
![TypeScript 6](https://img.shields.io/badge/TypeScript-6-3178C6?logo=typescript&logoColor=white)
![Vite 8](https://img.shields.io/badge/Vite-8-646CFF?logo=vite&logoColor=white)
![Vitest 5](https://img.shields.io/badge/Vitest-5-6E9F18?logo=vitest&logoColor=white)
![Node.js 24](https://img.shields.io/badge/Node.js-24-5FA04E?logo=nodedotjs&logoColor=white)

# cheongso (청소)

[![CI](https://github.com/kimminwoo93/cheongso/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/kimminwoo93/cheongso/actions/workflows/ci.yml)

디렉터리에 쌓인 파일을 정리해 주는 데스크톱 앱입니다. macOS와 Windows를 대상으로 합니다.

다운로드 폴더처럼 파일이 쌓이는 디렉터리를 등록해 두고, 프리셋(규칙 묶음)에 따라 한 번에 정리합니다. 무엇이 바뀔지 먼저 보여 주고, 확인한 뒤에만 파일을 건드립니다.

## 기능

- **자동 분류**: 확장자, 이름, 날짜(사진은 촬영 일시)를 기준으로 파일을 폴더로 나눕니다.
- **중복 제거**: 내용이 같은 파일을 찾아 하나만 남깁니다.
- **파일 최신화**: `보고서_v1`, `보고서_v2`, `보고서 (1)`처럼 같은 파일의 여러 버전 가운데 최신본만 남깁니다.
- **일괄 처리**: 여러 디렉터리를 한 번에 정리하고, 진행 상황과 결과를 보여 줍니다.
- **프리셋**: 정리 규칙을 묶어 디렉터리마다 지정합니다. 파일로 내보내고 가져올 수 있습니다.
- **실행 이력과 되돌리기**: 지난 실행을 확인하고, 이동과 이름 변경을 되돌립니다.
- **디렉터리 내용 보기**: 등록한 디렉터리의 파일을 앱 안에서 살펴봅니다.
- **영어 · 한국어**: 설정에서 언어를 고릅니다. 기본은 영어입니다.

## 파일을 다루는 원칙

- **미리보기가 먼저입니다.** 스캔 → 미리보기 → 확인 → 실행 순서를 따르고, 실행을 누르기 전에는 어떤 파일도 바꾸지 않습니다. 미리보기에서 항목을 하나씩 뺄 수 있습니다.
- **영구 삭제하지 않습니다.** "삭제"는 OS 휴지통이나 보관 폴더로 옮기는 것입니다.
- **되돌릴 수 있습니다.** 이동과 이름 변경은 실행 이력에서 되돌립니다. 휴지통으로 보낸 파일은 OS 휴지통에서 복원합니다.

자세한 내용은 [제품 개요(PRD-0000)](docs/prds/0000-product-overview.md)에 있습니다.

## 상태

버전 0.1.0이며, 배포된 설치 파일은 아직 없습니다. 쓰려면 아래 방법으로 소스에서 빌드합니다.

| OS      | 상태                                                       |
| ------- | ---------------------------------------------------------- |
| macOS   | 빌드와 테스트, 실제 화면 동작을 확인했습니다.              |
| Windows | 빌드와 테스트는 CI에서 확인했습니다. 화면은 확인 전입니다. |

## 소스에서 빌드하기

### 필요한 것

| 도구                                | 버전                                              |
| ----------------------------------- | ------------------------------------------------- |
| Node.js                             | 24 이상 (`.nvmrc`)                                |
| Rust ([rustup](https://rustup.rs/)) | `rust-toolchain.toml`에 고정된 버전이 자동 설치됨 |
| macOS                               | Xcode Command Line Tools                          |
| Windows                             | WebView2, MSVC 빌드 도구                          |

`cargo`가 `PATH`에 있어야 합니다. rustup을 설치한 뒤 셸에서 `cargo -V`가 동작하는지 확인하세요.

### 실행

```sh
git clone https://github.com/kimminwoo93/cheongso.git
cd cheongso
npm install
npm run tauri dev
```

### 명령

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

## 문서와 개발 방식

요구사항 문서(PRD)를 먼저 쓰고 승인된 뒤에 설계와 구현을 진행합니다. 요구사항이 바뀌면 코드보다 PRD를 먼저 고칩니다.

- [문서 체계와 작업 프로세스](docs/README.md)
- [PRD 목록](docs/prds/README.md)
- [설계 문서](docs/design/README.md)
- [와이어프레임](docs/wireframes/README.md)

작업은 `develop` 브랜치에서 하고 PR로 `main`에 병합합니다. PR마다 macOS와 Windows에서 린트, 테스트, 빌드를 돌립니다.

## 라이선스

아직 정하지 않았습니다.
