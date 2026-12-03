# 문서 체계

| 디렉터리                            | 담는 것                                | 답하는 질문              |
| ----------------------------------- | -------------------------------------- | ------------------------ |
| [prds/](prds/README.md)             | 제품 요구사항 문서(PRD)                | 무엇을, 왜 만드는가      |
| [design/](design/README.md)         | 설계 문서 (아키텍처, 데이터 모델, ADR) | 어떻게 만드는가          |
| [wireframes/](wireframes/README.md) | 화면 와이어프레임                      | 어떻게 보이고 동작하는가 |

## 작업 프로세스 (PRD 게이트)

```
PRD(Draft) → 검토 → PRD(Approved) → design → wireframes → 구현 → 검증
```

1. 모든 작업은 PRD에서 시작한다. 프로젝트 셋업도 예외가 아니다([PRD-0001](prds/0001-project-setup.md)).
2. PRD는 `Draft`로 작성해 검토를 받는다. 검토 의견은 PRD에 반영하고 "미결 질문"을 닫는다.
3. **`Approved`가 아닌 PRD에 대해서는 design·wireframe·코드 작업을 시작하지 않는다.**
4. design과 wireframe 문서는 근거가 되는 PRD 번호를 문서 머리말에 적는다.
5. 구현 중 요구사항이 바뀌면 코드보다 PRD를 먼저 고친다.

## 문서 간 연결

- PRD의 요구사항은 `FR-<PRD번호>-<일련번호>` (예: `FR-0004-03`), 비기능 요구사항은 `NFR-…` 형식의 ID를 갖는다.
- design·wireframe·테스트는 이 ID를 인용해 어떤 요구사항을 충족하는지 밝힌다.
- 공통 용어와 원칙은 [PRD-0000](prds/0000-product-overview.md)에만 정의하고 다른 문서는 링크한다.
