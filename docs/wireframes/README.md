# 와이어프레임

화면 구성과 흐름을 기록한다. 근거 PRD가 `Approved`가 된 뒤에 작성한다.

## 작성 규칙

- 화면 하나당 파일 하나: `SCR-NN-kebab-case-name.md` (예: `SCR-01-directory-list.md`).
- 문서 머리말에 근거 PRD와 충족하는 요구사항 ID(`FR-NNNN-XX`)를 적는다.
- 각 문서는 다음을 담는다: 화면 목적 · 레이아웃(ASCII 또는 이미지) · 구성 요소와 동작 · 상태(빈 상태/로딩/오류) · 다른 화면으로의 이동.
- 이미지를 쓰면 `assets/` 아래에 두고 화면 ID로 이름을 시작한다 (`assets/SCR-01-default.png`).
- 화면 간 흐름은 `flows.md`에 Mermaid로 그린다.

## 화면

화면 간 흐름과 공통 레이아웃은 [flows.md](flows.md)에 있다.

| ID                                      | 화면                      | 근거 PRD        | 상태     |
| --------------------------------------- | ------------------------- | --------------- | -------- |
| [SCR-01](SCR-01-directory-list.md)      | 디렉터리 리스트 (홈)      | 0002, 0006      | Approved |
| [SCR-02](SCR-02-presets.md)             | 프리셋 목록 · 편집        | 0002–0005       | Approved |
| [SCR-03](SCR-03-plan-preview.md)        | 작업 미리보기 (변경 계획) | 0000, 0003–0006 | Approved |
| [SCR-04](SCR-04-run-progress-report.md) | 진행 · 결과 리포트        | 0000, 0006      | Approved |
| [SCR-05](SCR-05-history.md)             | 실행 이력 · 되돌리기      | 0000, 0006      | Approved |
| [SCR-06](SCR-06-settings.md)            | 설정                      | 0000            | Approved |
| [SCR-07](SCR-07-directory-browser.md)   | 디렉터리 내용 보기        | 0007            | Approved |
