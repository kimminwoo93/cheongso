# ADR-0001: Tauri 2 + React + TypeScript

| 항목     | 값                                       |
| -------- | ---------------------------------------- |
| 상태     | 채택                                     |
| 결정일   | 2026-12-03                               |
| 근거 PRD | [0001](../../prds/0001-project-setup.md) |

## 배경

파일을 대량으로 스캔·해시·이동하는 데스크톱 앱을 macOS와 Windows용으로 만든다. Electron과 Rust 기반 중 무엇으로 갈지 정해야 했다.

## 결정

Rust 코어 + OS 내장 WebView 위의 React UI로 구성하는 Tauri 2를 쓴다. 패키지 매니저는 npm이다.

## 검토한 대안

- **Electron**: 언어가 하나고 렌더링이 일관되지만 설치 파일 100MB 이상, 메모리 사용이 크고, 대량 해시에 워커 스레드 설계가 필요하다.
- **순수 Rust GUI (egui, Slint)**: 가장 가볍지만 프리셋 편집·미리보기 목록 같은 화면의 구현 비용이 크다.

## 결과

- 설치 파일이 작다(macOS `.dmg` 약 2MB로 확인).
- 언어가 둘이 되고 Rust 빌드가 느리다.
- macOS(WKWebView)와 Windows(WebView2)에서 UI를 각각 확인해야 한다. Windows는 아직 미검증이다.
