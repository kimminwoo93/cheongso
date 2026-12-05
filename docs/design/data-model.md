# 데이터 모델

| 항목      | 값                                                                      |
| --------- | ----------------------------------------------------------------------- |
| 상태      | Approved (2026-12-03)                                                   |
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
  path: string; // 절대 경로 (심볼릭 링크를 푼 경로)
  alias: string; // 표시 이름
  presetId: string | null; // 프리셋 없음 허용 (PRD-0002 Q2)
  includeSubdirs: boolean; // 기본 false (FR-0000-10)
};
```

접근 상태(정상/경로 없음/폴더가 아님/권한 없음)와 파일 수·용량은 저장하지 않고 조회 시 계산한다. 마지막 실행 요약은 실행 이력(6절)에서 조회한다. 그 실행에서 이 디렉터리의 변경을 되돌렸으면 요약에 "되돌림" 또는 "일부 되돌림"을 함께 보여준다. 되돌리지 못한 이동이나 휴지통으로 보낸 파일이 남아 있으면 "일부 되돌림"이다(이력 화면의 표시도 같은 기준이다). 요약의 건수는 되돌리기 전 그대로이고, 되돌렸는지는 그 실행의 저널에서 읽는다.

## 3. 프리셋

```ts
type Preset = {
  id: string; // 기본 제공 프리셋은 "builtin:" 으로 시작
  name: string;
  description: string;
  builtIn: boolean; // 기본 제공 프리셋은 수정 불가 (FR-0002-25)
  dedupe: DedupeSettings | null; // null = 작업 꺼짐
  versions: VersionSettings | null;
  classify: ClassifySettings | null;
};

type Removal = { kind: "trash" } | { kind: "archive"; folder: string };
```

삭제 처리 방식(FR-0002-20)은 작업마다 다르므로 작업 설정 안에 둔다: 중복 제거는 `dedupe.removal`, 파일 최신화는 `versions.removal`.

기본 제공 프리셋은 코드에 정의하고 저장하지 않는다. `presets.json`에는 사용자 프리셋만 들어간다.

작업 순서는 **중복 제거 → 파일 최신화 → 자동 분류**로 고정이다(PRD-0006 Q1·Q2). 그래서 순서 필드를 두지 않고 작업별 설정의 유무로 켜고 끈다.

### 3.1 중복 제거 설정

```ts
type DedupeSettings = {
  keep: "oldest" | "newest" | "shortestName" | "shallowestPath"; // 기본 "oldest"
  minSizeBytes: number; // 기본 0
  removal: Removal; // 기본 휴지통 (FR-0004-20)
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
    custom: string[]; // 이름 끝에 맞춰 보는 정규식 (FR-0003-07). 파일에 없으면 빈 배열
  };
  keepPrevious: number; // 최신본 외에 남길 직전 버전 수, 기본 0
  archiveFolder: string; // 기본 "_이전 버전" (대상 디렉터리 기준 상대 경로)
  removal: "archive" | "trash"; // 기본 "archive" (FR-0003-20)
  stripMarkerFromLatest: boolean; // 기본 false (FR-0003-22)
};
```

`custom`의 정규식은 이름 조건의 정규식(3.3)과 같은 제한을 받고, 빈 글자와 맞으면 안 된다. 첫 번째 괄호에 잡힌 숫자가 있으면 버전 번호로 쓴다. 기본 표기보다 먼저 보고 한 이름에서 한 번만 벗긴다. 이 항목이 생기기 전에 저장한 파일에는 `custom`이 없으므로 없으면 빈 배열로 읽는다.

보관 시 파일명은 `<원래 이름>_<수정일 YYYYMMDD>.<확장자>`다(FR-0003-24).

### 3.3 자동 분류 설정

```ts
type ClassifySettings = {
  rules: ClassifyRule[]; // 위에서부터 처음 일치한 규칙 하나만 적용
  categories: { name: string; extensions: string[] }[]; // 표시 순서를 유지하는 목록
  unmatched: { kind: "leave" } | { kind: "move"; folder: string }; // 기본 "leave"
  onConflict: "rename" | "skip"; // 기본 "rename"
  dateSource: "modified" | "created" | "captured"; // 기본 "modified". "captured"는 촬영 일시, 없으면 수정 시각 (FR-0005-12)
  skipRecentMinutes: number; // 기본 0 = 꺼짐 (FR-0005-27)
};

type ClassifyRule = {
  id: string;
  conditions: Condition[]; // AND
  target: string; // 상대 경로, 변수 {연도} {월} {일} {확장자} {범주} 사용 가능. 영어 표기 {year} {month} {day} {ext} {category}도 언제나 받는다 (FR-0008-09)
};

type Condition =
  | { kind: "category"; name: string }
  | { kind: "extension"; anyOf: string[] }
  | {
      kind: "name";
      match: "contains" | "startsWith" | "endsWith" | "regex";
      text: string;
    }
  | { kind: "modifiedBefore"; days: number }
  | { kind: "size"; minBytes: number | null; maxBytes: number | null };
```

`match: "regex"`의 `text`는 정규식이다(FR-0005-04). 확장자를 뺀 이름에 대소문자 구분 없이 맞추고, 200자까지이며, 저장할 때 읽을 수 있는지 검사한다. 스캔할 때도 프리셋을 다시 검사해서, 읽을 수 없는 정규식이 든 프리셋을 쓰는 디렉터리는 건너뛴다(`skipped: "invalidPreset"`). 이렇게 값의 종류만 늘어날 때는 `formatVersion`을 올리지 않는다. 대신 이전 버전의 앱은 새 값이 든 파일을 읽지 못한다.

`target`은 대상 디렉터리를 벗어날 수 없다. `.`, `..`, 절대 경로, OS가 허용하지 않는 폴더 이름은 저장 시 거부한다(FR-0005-10, NFR-0005-03). 보관 폴더와 "맞는 규칙 없음" 폴더도 같은 검사를 받는다.

기본 범주(FR-0005-05, PRD-0005 Q5):

| 범주      | 확장자                                                                                    |
| --------- | ----------------------------------------------------------------------------------------- |
| 문서      | pdf doc docx xls xlsx ppt pptx hwp hwpx txt md rtf csv odt ods odp pages numbers key epub |
| 이미지    | jpg jpeg png gif bmp webp svg heic heif tif tiff ico raw psd ai                           |
| 동영상    | mp4 mov avi mkv wmv flv webm m4v                                                          |
| 오디오    | mp3 wav flac aac m4a ogg wma                                                              |
| 압축 파일 | zip rar 7z tar gz bz2 xz tgz alz egg                                                      |
| 설치 파일 | dmg pkg exe msi deb rpm apk appimage                                                      |

### 3.4 프리셋 파일 (내보내기)

```json
{ "formatVersion": 1, "kind": "cheongso-preset", "preset": { … } }
```

가져올 때 `kind`와 `formatVersion`을 확인하고 프리셋 전체를 다시 검증한다. 가져온 프리셋은 항상 새 ID를 받고 기본 제공 프리셋이 되지 않는다(FR-0002-26).

## 4. 스캔 결과

```ts
type FileEntry = {
  path: string; // 절대 경로
  name: string; // NFC로 정규화한 파일명
  size: number;
  modifiedMs: number; // Unix epoch 밀리초
  createdMs: number | null; // 파일 시스템이 제공하지 않으면 null
};
```

시각은 스캔 시점과 실행 직전의 값을 정확히 비교해야 하므로(FR-0004-21) 문자열이 아니라 밀리초 정수로 둔다.

## 5. 계획

```ts
type Plan = {
  id: string;
  createdMs: number;
  directories: DirectoryPlan[];
  overlaps: { outer: string; inner: string }[]; // 함께 고른 디렉터리 중 포함 관계인 쌍 (FR-0006-06)
  cross: { groups: CrossGroup[] } | null; // 디렉터리 사이의 중복. 찾으라고 하기 전에는 null (FR-0004-06)
};

type DirectoryPlan = {
  directoryId: string;
  alias: string;
  path: string;
  skipped: "noPreset" | "unavailable" | "noTasks" | null; // 건너뛴 사유
  included: boolean; // 미리보기에서 디렉터리 단위 제외
  preset: { id: string; name: string; temporary: boolean } | null; // 계획에 쓴 프리셋. temporary면 이번 실행에만 쓴다 (FR-0006-05)
  excludedTasks: Task[]; // 이번 실행에서만 끈 작업. 프리셋은 그대로다 (FR-0006-05/11)
  dedupe: DedupePlan | null;
  versions: VersionPlan | null;
  classify: ClassifyPlan | null;
};

type DedupePlan = { removal: Removal; groups: DuplicateGroup[] }; // 확보 예상 용량은 UI가 그룹에서 계산
type DuplicateGroup = {
  id: string;
  size: number;
  files: FileEntry[];
  keep: string[]; // 남길 파일 경로, 항상 1개 이상 (FR-0004-13)
  included: boolean;
};

type VersionPlan = { removal: Removal; groups: VersionGroup[] };
type VersionGroup = {
  id: string;
  baseName: string; // 버전 표기를 뗀 이름, 확장자 제외
  extension: string | null;
  files: (FileEntry & {
    order: number; // 1이 가장 오래된 버전. 배열도 이 순서다
    marker: string | null;
    archivedName: string; // 보관 폴더에서의 이름: 수정일을 붙임 (FR-0003-24)
    strippedName: string | null; // 최신본으로 남을 때 바꿀 이름 (FR-0003-22)
  })[];
  keep: string[];
  needsReview: boolean; // 이름 순서와 시각 순서가 어긋남 (FR-0003-11)
  included: boolean; // needsReview면 기본 false
};

type ClassifyPlan = {
  moves: ClassifyMove[];
  newFolders: string[]; // 실행하면 새로 만들어질 폴더 (상대 경로)
  unmatchedCount: number; // 규칙에 걸리지 않아 남는 파일 수
  recentCount: number; // 최근에 수정되어 건너뛴 파일 수 (FR-0005-27)
  duplicates: Removal | null; // 같은 내용의 파일을 처리하는 방식. null이면 내용을 비교하지 않음
};
type ClassifyMove = {
  id: string;
  file: FileEntry;
  ruleId: string | null;
  folder: string; // 대상 폴더, 디렉터리 기준 상대 경로 (`/` 구분)
  name: string; // 대상 폴더에서의 파일명. 충돌 처리까지 반영
  conflict: "renamed" | "skipped" | "duplicate" | null;
  customFolder: boolean; // 미리보기에서 대상 폴더를 바꿨다
  included: boolean; // conflict가 "skipped"면 값과 무관하게 실행하지 않는다
};
```

UI에 보이는 그룹·이동 항목에서 실제 `Action` 목록을 만드는 것은 코어가 실행 시점에 한다.

미리보기의 편집은 다음 중 하나다. 코어는 `keep`이 비어 있거나 그룹에 없는 경로를 담고 있으면 거부한다(FR-0004-13).

```ts
type PlanEdit =
  | { kind: "directory"; directoryId: string; included: boolean }
  | {
      kind: "group";
      directoryId: string;
      task: "dedupe" | "versions";
      groupId: string;
      included: boolean;
    }
  | {
      kind: "keep";
      directoryId: string;
      task: "dedupe" | "versions";
      groupId: string;
      keep: string[];
    }
  | { kind: "crossGroup"; groupId: string; included: boolean }
  | { kind: "crossKeep"; groupId: string; keep: string[] }
  | { kind: "task"; directoryId: string; task: Task; included: boolean }
  | { kind: "move"; directoryId: string; moveId: string; included: boolean }
  | { kind: "target"; directoryId: string; moveId: string; folder: string };
```

앞 작업을 편집하면 코어는 그 디렉터리의 뒤 작업을 다시 계산한다(앞 작업이 가져가는 파일이 달라지므로): 중복 그룹을 고치면 버전 그룹과 분류 항목을, 버전 그룹을 고치면 분류 항목을 다시 만든다. 파일 구성이 그대로인 버전 그룹과, 사용자가 제외했거나 대상 폴더를 바꾼 분류 항목은 편집을 유지한다.

계획은 메모리에만 있고 한 번 실행하면 사라진다. 미리보기는 한 번에 하나다.

## 6. 실행과 이력

```ts
type Action =
  | { kind: "move"; from: string; to: string }
  | { kind: "trash"; path: string }
  | { kind: "createDir"; path: string };

type SkipReason = "missing" | "changed" | "keepChanged" | "targetExists";

type JournalEntry = {
  seq: number;
  directoryId: string;
  task: "dedupe" | "versions" | "classify";
  action: Action;
  result:
    | { status: "pending" } // 시작만 기록됨: 결과를 쓰기 전에 앱이 종료
    | { status: "done" }
    | { status: "skipped"; reason: SkipReason }
    | { status: "failed"; detail: string };
  bytes: number;
  undone: boolean;
};

type RunSummary = {
  done: number;
  skipped: number;
  failed: number;
  reclaimedBytes: number; // 휴지통으로 보낸 용량. 보관 폴더 이동은 포함하지 않는다
};

type Run = {
  id: string;
  startedMs: number;
  finishedMs: number | null; // null = 비정상 종료
  cancelled: boolean;
  directories: {
    directoryId: string;
    alias: string;
    path: string;
    summary: RunSummary;
    tasks: { task: Task; summary: RunSummary }[]; // 변경이 기록된 작업만 (FR-0006-23)
  }[];
  undoable: number; // 되돌릴 수 있는 이동의 수
  trashed: number; // 휴지통으로 보낸 파일 수 (앱에서 되돌릴 수 없음)
  undoneMs: number | null;
};

type RunReport = {
  run: Run;
  problems: JournalEntry[]; // 건너뜀·실패 항목
  skipped: { directoryId: string; alias: string; reason: SkipDirectory }[]; // 처리하지 못한 디렉터리
};
```

- `history/index.json`에는 `Run` 목록을, `<runId>.jsonl`에는 `JournalEntry`를 한 줄씩 기록한다.
- 파일을 건드리는 변경은 수행 **전에** `pending` 줄을 쓰고, 수행 뒤 같은 `seq`로 결과 줄을 한 번 더 쓴다. 읽을 때는 같은 `seq`의 마지막 줄이 이긴다. 되돌리기는 `pending`으로 남은 이동도 실제로 옮겨졌으면 되돌린다(NFR-0000-03).
- 일괄 실행 1회가 `Run` 하나다(FR-0006-24). 되돌리기는 `Run` 전체 또는 `directoryId` 단위로 한다.
- 되돌리기는 `done` 상태인 `move`를 역순으로 되돌리고, 그 실행이 만든 빈 폴더를 제거한다. `trash`는 되돌리지 않고 OS 휴지통 복원을 안내한다(FR-0000-05).
- 보존: 기본은 최근 30일 또는 100건 중 큰 쪽(PRD-0000 Q3). 설정에서 바꾼다(7절).

## 7. 앱 설정

```ts
type Settings = {
  historyRetention: { days: number; minRuns: number }; // 기본 30, 100
  quickRun: boolean; // 기본 false. 미리보기 없이 실행하는 "빠른 실행"을 쓸 수 있게 한다 (FR-0006-14)
  language: "en" | "ko"; // 기본 "en" (PRD-0008)
};
```

- `settings.json`에 저장한다. 파일이 없으면 기본값이다.
- `days`는 1~3650, `minRuns`는 0~10000. 벗어나면 저장하지 않고, 파일에 그런 값이 있으면 읽지 않는다. 항목이 빠졌거나 모르는 항목이 있는 파일도 읽지 않는다. 다만 `quickRun`은 나중에 생긴 항목이라 없으면 `false`로 읽는다. 반대로 `quickRun`이 든 파일을 이전 버전의 앱이 읽으면 모르는 항목이라 읽지 못하고, 아래처럼 이력을 정리하지 않는 쪽으로 동작한다.
- 방금 끝낸 실행은 기간과 상관없이 남긴다.
- 기간 안의 실행과 최근 `minRuns`건을 모두 남긴다. 정리는 실행이 끝날 때 한다. 설정을 바꾼 것만으로는 이력을 지우지 않는다.
- 설정 파일을 읽지 못하면 이력을 정리하지 않는다. 기본값으로 정리하면 사용자가 늘려 둔 이력이 지워지기 때문이다.
- `language`도 나중에 생긴 항목이라 없으면 `"en"`으로 읽는다(FR-0008-02). 모르는 값(`"fr"`)이 든 파일은 읽지 않는다. 설정을 읽지 못하면 앱은 영어로 켜진다(NFR-0008-03).
- 언어가 정하는 것(PRD-0008):
  - 기본 제공 프리셋의 이름·설명·범주 이름·폴더 이름. 기본 제공 프리셋은 저장하지 않고 읽을 때마다 지금 언어로 만든다. ID(`builtin:downloads`, `builtin:versions`)는 언어와 무관하므로 디렉터리와의 연결은 유지된다.
  - 새 프리셋에 미리 채우는 기본값(범주, 보관 폴더)과 화면이 넣어 주는 변수 표기.
  - `{범주}`에 들지 않는 파일의 `기타`/`Other`, `{확장자}`가 없는 파일의 `확장자 없음`/`No extension`.
  - 저장된 사용자 프리셋은 언어를 바꿔도 고쳐 쓰지 않는다.
- 계획은 만들 때의 언어를 갖고 있다. 미리보기를 만든 뒤 언어를 바꿔도, 계획을 고쳐 다시 계산할 때와 실행할 때 미리보기에 보인 폴더 이름 그대로다(FR-0008-14).
