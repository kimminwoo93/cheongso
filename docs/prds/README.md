# PRD

## 목록

| 번호                                       | 제목                     | 상태     |
| ------------------------------------------ | ------------------------ | -------- |
| [0000](0000-product-overview.md)           | 제품 개요                | Approved |
| [0001](0001-project-setup.md)              | 프로젝트 셋업            | Approved |
| [0002](0002-directory-list-and-presets.md) | 디렉터리 리스트 · 프리셋 | Approved |
| [0003](0003-file-version-cleanup.md)       | 파일 최신화              | Approved |
| [0004](0004-duplicate-removal.md)          | 중복 파일 제거           | Approved |
| [0005](0005-auto-classification.md)        | 파일 자동 분류           | Approved |
| [0006](0006-batch-processing.md)           | 일괄 처리                | Approved |
| [0007](0007-directory-browser.md)          | 디렉터리 내용 보기       | Approved |
| [0008](0008-language-setting.md)           | 언어 설정                | Approved |

## 작성 규칙

- 파일명: `NNNN-kebab-case-title.md`. 번호는 4자리, 순차 증가, 재사용하지 않는다.
- 새 PRD는 [_template.md](_template.md)를 복사해 시작한다.
- 상태를 바꾸면 이 목록의 상태도 함께 고친다.
- 요구사항 ID는 `FR-NNNN-XX` / `NFR-NNNN-XX`. 한번 부여한 ID는 바꾸지 않고, 삭제한 항목의 번호는 비워 둔다.
- 요구사항 우선순위: `P0`(1차 버전 필수) / `P1`(1차 버전 목표) / `P2`(이후).

## 상태값

| 상태         | 의미                                     |
| ------------ | ---------------------------------------- |
| `Draft`      | 작성 중이거나 검토 전                    |
| `In Review`  | 검토 진행 중                             |
| `Approved`   | 승인됨 — design·wireframe·구현 시작 가능 |
| `Superseded` | 다른 PRD로 대체됨 (대체 문서 링크 필수)  |

`Approved`로의 변경은 사용자(제품 책임자)만 결정한다.
