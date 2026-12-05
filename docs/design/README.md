# 설계 문서

PRD가 정한 "무엇"을 "어떻게" 구현할지 기록한다. 근거 PRD가 `Approved`가 된 뒤에 작성한다.

## 문서

| 문서                                                           | 내용                                              | 상태     |
| -------------------------------------------------------------- | ------------------------------------------------- | -------- |
| [architecture.md](architecture.md)                             | 계층, 처리 흐름, 코어 모듈, 커맨드·이벤트         | Approved |
| [data-model.md](data-model.md)                                 | 디렉터리·프리셋·계획·실행 이력의 타입과 저장 형식 | Approved |
| [adr/0001-tauri-stack.md](adr/0001-tauri-stack.md)             | Tauri 2 + React + TypeScript                      | 채택     |
| [adr/0002-json-file-storage.md](adr/0002-json-file-storage.md) | 앱 데이터는 JSON 파일로 저장                      | 채택     |

기능별 상세 설계가 필요하면 `features/NNNN-title.md`로 추가한다. 번호는 근거 PRD 번호와 맞춘다.

## 작성 규칙

- 문서 머리말에 근거 PRD와 충족하는 요구사항 ID(`FR-NNNN-XX`)를 적는다.
- ADR은 배경 · 결정 · 검토한 대안 · 결과 네 절로 쓴다. 결정이 바뀌면 고치지 않고 새 ADR로 대체한다.
- 다이어그램은 Mermaid로 문서 안에 넣는다.
