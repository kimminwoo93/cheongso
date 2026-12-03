# cheongso 작업 규칙

디렉터리에 놓인 파일을 자동 정리하는 PC 앱(Tauri 2 예정) 저장소.

## 언어

- 설명·진행 보고·결과 요약은 가급적 한글로 작성한다. 코드, 명령어, 경로, 식별자, 에러 원문은 원문 그대로 둔다.
- `docs/**` 문서는 한국어로 작성한다.

## 브랜치

- 작업은 `develop` 브랜치에서 진행한다. `main`에 직접 작업하지 않는다.
- 커밋·푸시는 사용자가 요청할 때만 한다.

## PRD 게이트

- 순서: PRD(Draft) → 검토 → PRD(Approved) → design → wireframes → 구현 → 검증
- 상태가 `Approved`가 아닌 PRD에 대해서는 design·wireframe·코드 작업을 시작하지 않는다.
  검토 없이 구현이 앞서가면 요구사항이 사후에 맞춰지기 때문이다.
- PRD 상태를 `Approved`로 바꾸는 것은 사용자만 결정한다.
- 문서 체계와 작성 규칙은 [docs/README.md](docs/README.md)를 따른다.
