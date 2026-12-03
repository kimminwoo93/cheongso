# 데이터 모델

| 항목      | 값                                                                      |
| --------- | ----------------------------------------------------------------------- |
| 상태      | Draft                                                                   |
| 작성일    | 2026-12-03                                                              |
| 근거 PRD  | 0000, 0002–0006                                                         |
| 관련 문서 | [아키텍처](architecture.md) · [ADR-0002](adr/0002-json-file-storage.md) |

타입은 TypeScript 표기로 적는다. Rust 쪽은 같은 구조의 `serde` 타입을 둔다. 필드 이름은 JSON에서 camelCase다.

## 1. 저장 위치

OS 표준 앱 데이터 경로 아래에 둔다(NFR-0000-05).

```
<앱 데이터>/
├── directories.json      # 대상 디렉터리 목록
├── presets.json          # 사용자 프리셋
├── settings.json         # 앱 설정
├── hash-cache.json       # 해시 캐시 (지워져도 무방)
└── history/
    ├── index.json        # 실행 목록 요약
    └── <runId>.jsonl     # 실행 저널 (한 줄 = 변경 1건)
```

모든 JSON 파일은 최상위에 `formatVersion`을 갖고, 임시 파일에 쓴 뒤 rename으로 교체한다.

## 2. 대상 디렉터리

```ts
type Directory = {
  id: string; // UUID
  path: string; // 절대 경로
  alias: string; // 표시 이름
  presetId: string | null; // 프리셋 없음 허용 (PRD-0002 Q2)
  includeSubdirs: boolean; // 기본 false (FR-0000-10)
  lastRun: { runId: string; finishedAt: string; summary: RunSummary } | null;
};
```

접근 상태(정상/경로 없음/권한 없음)와 파일 수·용량은 저장하지 않고 조회 시 계산한다.

## 3. 프리셋

```ts
type Preset = {
  id: string;
  name: string;
  description: string;
  builtIn: boolean; // 기본 제공 프리셋은 수정 불가 (FR-0002-25)
  removal: Removal; // 삭제 처리 방식 (FR-0002-20)
  dedupe: DedupeSettings | null; // null = 작업 꺼짐
  versions: VersionSettings | null;
  classify: ClassifySettings | null;
};

type Removal = { kind: "trash" } | { kind: "archive"; folder: string };
```

작업 순서는 **중복 제거 → 파일 최신화 → 자동 분류**로 고정이다(PRD-0006 Q1·Q2). 그래서 순서 필드를 두지 않고 작업별 설정의 유무로 켜고 끈다.

### 3.1 중복 제거 설정

```ts
type DedupeSettings = {
  keep: "oldest" | "newest" | "shortestName" | "shallowestPath"; // 기본 "oldest"
  minSizeBytes: number; // 기본 0
};
```

### 3.2 파일 최신화 설정

```ts
type VersionSettings = {
  markers: {
    copyNumber: boolean; // "이름 (1)"            기본 true
    versionSuffix: boolean; // "_v2", "_rev3"       기본 true
    copyLabel: boolean; // " - 복사본", " copy"    기본 true
    dateSuffix: boolean; // "_20261203"           기본 false (PRD-0003 Q2)
    statusSuffix: string[]; // ["최종", "final", …]  빈 배열 = 꺼짐
  };
  keepPrevious: number; // 최신본 외에 남길 직전 버전 수, 기본 0
  archiveFolder: string; // 기본 "_이전 버전" (대상 디렉터리 기준 상대 경로)
  removal: "archive" | "trash"; // 기본 "archive" (FR-0003-20)
  stripMarkerFromLatest: boolean; // 기본 false (FR-0003-22)
};
```

보관 시 파일명은 `<원래 이름>_<수정일 YYYYMMDD>.<확장자>`다(FR-0003-24).

### 3.3 자동 분류 설정

```ts
type ClassifySettings = {
  rules: ClassifyRule[]; // 위에서부터 처음 일치한 규칙 하나만 적용
  categories: Record<string, string[]>; // 범주 이름 → 확장자 목록
  unmatched: { kind: "leave" } | { kind: "move"; folder: string }; // 기본 "leave"
  onConflict: "rename" | "skip"; // 기본 "rename"
  dateSource: "modified" | "created"; // 기본 "modified"
  skipRecentMinutes: number; // 기본 0 = 꺼짐 (FR-0005-27)
};

type ClassifyRule = {
  id: string;
  conditions: Condition[]; // AND
  target: string; // 상대 경로, 변수 {연도} {월} {일} {확장자} {범주} 사용 가능
};

type Condition =
  | { kind: "category"; name: string }
  | { kind: "extension"; anyOf: string[] }
  | {
      kind: "name";
      match: "contains" | "startsWith" | "endsWith";
      text: string;
    }
  | { kind: "modifiedBefore"; days: number }
  | { kind: "size"; minBytes?: number; maxBytes?: number };
```

`target`은 대상 디렉터리를 벗어날 수 없다. `..`과 절대 경로는 저장 시 거부한다(FR-0005-10).

## 4. 스캔 결과

```ts
type FileEntry = {
  path: string; // 절대 경로
  name: string; // NFC로 정규화한 파일명
  size: number;
  modifiedAt: string; // ISO 8601
  createdAt: string | null; // 파일 시스템이 제공하지 않으면 null
};
```

## 5. 계획

```ts
type Plan = {
  id: string;
  createdAt: string;
  directories: DirectoryPlan[];
};

type DirectoryPlan = {
  directoryId: string;
  skipped: string | null; // 건너뛴 사유 (프리셋 없음, 경로 없음 등)
  included: boolean; // 미리보기에서 디렉터리 단위 제외
  dedupe: DedupePlan | null;
  versions: VersionPlan | null;
  classify: ClassifyPlan | null;
};

type DedupePlan = { groups: DuplicateGroup[]; reclaimBytes: number };
type DuplicateGroup = {
  id: string;
  size: number;
  files: FileEntry[];
  keep: string[]; // 남길 파일 경로, 항상 1개 이상 (FR-0004-13)
  included: boolean;
};

type VersionPlan = { groups: VersionGroup[] };
type VersionGroup = {
  id: string;
  baseName: string;
  files: (FileEntry & { order: number; marker: string | null })[];
  keep: string[];
  needsReview: boolean; // 이름 순서와 시각 순서가 어긋남 (FR-0003-11)
  included: boolean; // needsReview면 기본 false
};

type ClassifyPlan = {
  moves: ClassifyMove[];
  newFolders: string[];
  unmatchedCount: number;
};
type ClassifyMove = {
  id: string;
  file: FileEntry;
  ruleId: string | null;
  targetPath: string; // 충돌 처리까지 반영한 최종 경로
  renamed: boolean;
  included: boolean;
};
```

UI에 보이는 그룹·이동 항목에서 실제 `Action` 목록을 만드는 것은 코어가 실행 시점에 한다.

## 6. 실행과 이력

```ts
type Action =
  | { kind: "move"; from: string; to: string }
  | { kind: "trash"; path: string }
  | { kind: "createDir"; path: string };

type JournalEntry = {
  seq: number;
  directoryId: string;
  task: "dedupe" | "versions" | "classify";
  action: Action;
  result: { status: "done" } | { status: "skipped" | "failed"; reason: string };
  bytes: number;
  undone: boolean;
};

type RunSummary = {
  done: number;
  skipped: number;
  failed: number;
  reclaimedBytes: number;
};

type Run = {
  id: string;
  startedAt: string;
  finishedAt: string | null; // null = 비정상 종료
  cancelled: boolean;
  directories: { directoryId: string; path: string; summary: RunSummary }[];
};
```

- `history/index.json`에는 `Run` 목록을, `<runId>.jsonl`에는 `JournalEntry`를 한 줄씩 기록한다.
- 일괄 실행 1회가 `Run` 하나다(FR-0006-24). 되돌리기는 `Run` 전체 또는 `directoryId` 단위로 한다.
- 되돌리기는 `done` 상태인 `move`를 역순으로 되돌리고, 그 실행이 만든 빈 폴더를 제거한다. `trash`는 되돌리지 않고 OS 휴지통 복원을 안내한다(FR-0000-05).
- 보존: 최근 30일 또는 100건 중 큰 쪽(PRD-0000 Q3).

## 7. 앱 설정

```ts
type Settings = {
  language: "ko";
  historyRetention: { days: number; minRuns: number }; // 기본 30, 100
};
```
