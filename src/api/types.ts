// docs/design/data-model.md, src-tauri/crates/core/src/model.rs와 맞춘다.

export type DirectoryStatus =
  "ok" | "missing" | "notADirectory" | "noPermission";

export type Directory = {
  id: string;
  path: string;
  alias: string;
  presetId: string | null;
  includeSubdirs: boolean;
};

export type DirectoryView = Directory & {
  status: DirectoryStatus;
  /** 마지막으로 끝난 실행. */
  lastRun: LastRun | null;
};

export type RunSummary = {
  done: number;
  skipped: number;
  failed: number;
  /** 휴지통으로 보내 확보한 용량. */
  reclaimedBytes: number;
};

export type LastRun = {
  runId: string;
  finishedMs: number;
  summary: RunSummary;
  /** 이 디렉터리의 변경을 되돌렸는지. 요약의 건수는 되돌리기 전 그대로다. */
  undone: "no" | "partly" | "all";
};

/** 정리 작업의 대상이 되는 파일 하나. */
export type FileEntry = {
  path: string;
  name: string;
  size: number;
  modifiedMs: number;
  createdMs: number | null;
};

export type DuplicateGroup = {
  id: string;
  size: number;
  files: FileEntry[];
  /** 남길 파일의 경로. 항상 하나 이상. */
  keep: string[];
  included: boolean;
};

export type SkipDirectory =
  "noPreset" | "invalidPreset" | "unavailable" | "noTasks";

export type DirectoryPlan = {
  directoryId: string;
  alias: string;
  path: string;
  skipped: SkipDirectory | null;
  included: boolean;
  /** 이 계획을 만든 프리셋. 프리셋 없이 건너뛴 디렉터리에는 없다. */
  preset: { id: string; name: string; temporary: boolean } | null;
  /** 이번 실행에서만 끈 작업. */
  excludedTasks: Task[];
  dedupe: { removal: Removal; groups: DuplicateGroup[] } | null;
  versions: { removal: Removal; groups: VersionGroup[] } | null;
  classify: ClassifyPlan | null;
};

export type ClassifyMove = {
  id: string;
  file: FileEntry;
  /** 일치한 규칙. 규칙 없이 "기타" 폴더로 가는 파일은 null. */
  ruleId: string | null;
  /** 대상 폴더. 디렉터리 기준 상대 경로. */
  folder: string;
  /** 대상 폴더에서의 파일명 (충돌 처리 반영). */
  name: string;
  /**
   * renamed: 번호를 붙임 · skipped: 옮기지 않음 · duplicate: 같은 내용이 이미 있어 중복으로 처리 ·
   * blocked: 대상 폴더 경로에 파일이나 링크가 있어 옮길 수 없음
   */
  conflict: "renamed" | "skipped" | "duplicate" | "blocked" | null;
  customFolder: boolean;
  included: boolean;
};

export type ClassifyPlan = {
  moves: ClassifyMove[];
  newFolders: string[];
  /** 규칙에 걸리지 않아 남는 파일 수. */
  unmatchedCount: number;
  /** 최근에 수정되어 건너뛴 파일 수. */
  recentCount: number;
  /** 같은 내용의 파일을 처리하는 방식. */
  duplicates: Removal | null;
};

export type VersionFile = FileEntry & {
  /** 판단한 버전 순서. 1이 가장 오래된 버전. */
  order: number;
  /** 이름에서 찾은 버전 표기. */
  marker: string | null;
  /** 보관 폴더로 옮길 때의 이름 (수정일을 붙임). */
  archivedName: string;
  /** 최신본으로 남을 때 표기를 떼고 바꿀 이름. */
  strippedName: string | null;
};

export type VersionGroup = {
  id: string;
  baseName: string;
  extension: string | null;
  /** 버전 순서대로. 마지막이 최신본. */
  files: VersionFile[];
  keep: string[];
  /** 이름의 순서와 수정 시각의 순서가 어긋남. 기본으로 제외된다. */
  needsReview: boolean;
  included: boolean;
};

export type Task = "dedupe" | "versions" | "classify";

/** 변경 계획. 원본은 코어가 갖고, UI는 편집만 보낸다. */
export type Plan = {
  id: string;
  createdMs: number;
  directories: DirectoryPlan[];
  /** 함께 정리하는 디렉터리 가운데 한쪽이 다른 쪽을 포함하는 쌍. */
  overlaps: { outer: string; inner: string }[];
  /** 디렉터리 사이의 중복. 찾으라고 하기 전에는 null. */
  cross: { groups: CrossGroup[] } | null;
};

/** 서로 다른 디렉터리에 있는, 내용이 같은 파일들. */
export type CrossGroup = {
  id: string;
  size: number;
  files: (FileEntry & { directoryId: string })[];
  keep: string[];
  included: boolean;
};

export type PlanEdit =
  | { kind: "directory"; directoryId: string; included: boolean }
  | {
      kind: "group";
      directoryId: string;
      task: Task;
      groupId: string;
      included: boolean;
    }
  | {
      kind: "keep";
      directoryId: string;
      task: Task;
      groupId: string;
      keep: string[];
    }
  | { kind: "crossGroup"; groupId: string; included: boolean }
  | { kind: "crossKeep"; groupId: string; keep: string[] }
  | { kind: "task"; directoryId: string; task: Task; included: boolean }
  | { kind: "move"; directoryId: string; moveId: string; included: boolean }
  | { kind: "target"; directoryId: string; moveId: string; folder: string };

export type Progress = {
  stage: "scan" | "hash" | "execute" | "undo";
  directory: string;
  /** 실행 중인 작업. 스캔과 되돌리기에서는 null. */
  task: Task | null;
  done: number;
  total: number;
  bytesDone: number;
  bytesTotal: number;
  current: string | null;
};

export type Action =
  | { kind: "move"; from: string; to: string }
  | { kind: "trash"; path: string }
  | { kind: "createDir"; path: string };

export type SkipReason = "missing" | "changed" | "keepChanged" | "targetExists";

export type Outcome =
  /** 결과를 기록하기 전에 앱이 종료됐다. */
  | { status: "pending" }
  | { status: "done" }
  | { status: "skipped"; reason: SkipReason }
  | { status: "failed"; detail: string };

export type JournalEntry = {
  seq: number;
  directoryId: string;
  task: Task;
  action: Action;
  result: Outcome;
  bytes: number;
  undone: boolean;
};

export type RunDirectory = {
  directoryId: string;
  alias: string;
  path: string;
  summary: RunSummary;
  /** 작업별 집계. 변경이 기록된 작업만 들어 있다. */
  tasks: { task: Task; summary: RunSummary }[];
};

export type Run = {
  id: string;
  startedMs: number;
  /** null이면 비정상 종료. */
  finishedMs: number | null;
  cancelled: boolean;
  directories: RunDirectory[];
  /** 되돌릴 수 있는 변경(이동)의 수. */
  undoable: number;
  /** 휴지통으로 보낸 파일 수. 앱에서 되돌릴 수 없다. */
  trashed: number;
  undoneMs: number | null;
};

export type RunReport = {
  run: Run;
  problems: JournalEntry[];
  /** 처리하지 못하고 건너뛴 디렉터리. */
  skipped: { directoryId: string; alias: string; reason: SkipDirectory }[];
};

export type UndoReport = {
  run: Run;
  restored: number;
  problems: { path: string; result: Outcome }[];
};

export type DirectoryEdit = Pick<
  Directory,
  "alias" | "presetId" | "includeSubdirs"
>;

export type DirectoryStats = { files: number; bytes: number };

export type Exclusion = "hidden" | "symlink" | "partialDownload";

/** 디렉터리 안의 항목 하나. (PRD-0007) */
export type Entry = {
  name: string;
  isFolder: boolean;
  extension: string | null;
  category: string | null;
  size: number | null;
  modifiedMs: number | null;
  excluded: Exclusion | null;
};

export type Listing = { location: string[]; entries: Entry[] };

export type Removal = { kind: "trash" } | { kind: "archive"; folder: string };

export type DedupeKeep =
  "oldest" | "newest" | "shortestName" | "shallowestPath";

export type DedupeSettings = {
  keep: DedupeKeep;
  minSizeBytes: number;
  removal: Removal;
};

export type VersionSettings = {
  markers: {
    copyNumber: boolean;
    versionSuffix: boolean;
    copyLabel: boolean;
    dateSuffix: boolean;
    statusSuffix: string[];
    /** 이름 끝에 맞춰 보는 정규식. */
    custom: string[];
  };
  keepPrevious: number;
  archiveFolder: string;
  removal: "archive" | "trash";
  stripMarkerFromLatest: boolean;
};

export type NameMatch = "contains" | "startsWith" | "endsWith" | "regex";

export type Condition =
  | { kind: "category"; name: string }
  | { kind: "extension"; anyOf: string[] }
  | { kind: "name"; match: NameMatch; text: string }
  | { kind: "modifiedBefore"; days: number }
  | { kind: "size"; minBytes: number | null; maxBytes: number | null };

export type ClassifyRule = {
  id: string;
  conditions: Condition[];
  target: string;
};

export type Category = { name: string; extensions: string[] };

export type ClassifySettings = {
  rules: ClassifyRule[];
  categories: Category[];
  unmatched: { kind: "leave" } | { kind: "move"; folder: string };
  onConflict: "rename" | "skip";
  dateSource: "modified" | "created" | "captured";
  skipRecentMinutes: number;
};

export type Preset = {
  id: string;
  name: string;
  description: string;
  builtIn: boolean;
  dedupe: DedupeSettings | null;
  versions: VersionSettings | null;
  classify: ClassifySettings | null;
};

export type PresetDefaults = {
  dedupe: DedupeSettings;
  versions: VersionSettings;
  classify: ClassifySettings;
  variables: string[];
};

export type Rejection =
  | "notAbsolute"
  | "notFound"
  | "notADirectory"
  | "noPermission"
  | "systemDirectory"
  | "homeDirectory"
  | "alreadyRegistered";

export type InvalidReason =
  | "empty"
  | "absolute"
  | "escapesDirectory"
  | "forbiddenCharacter"
  | "reservedName"
  | "unknownVariable"
  | "unknownCategory"
  | "duplicateName"
  | "noConditions"
  | "invalidRange"
  | "invalidPattern"
  | "matchesEmpty";

/** 화면과 알림, 기본 제공 프리셋이 쓰는 언어. src-tauri/crates/core/src/lang.rs (PRD-0008) */
export type Language = "en" | "ko";

/** 앱 설정. src-tauri/crates/core/src/settings.rs */
export type Settings = {
  /** 기간 안의 실행과 최근 minRuns건을 모두 남긴다. */
  historyRetention: { days: number; minRuns: number };
  /** 미리보기 없이 바로 실행하는 "빠른 실행"을 쓸 수 있는가. (FR-0006-14) */
  quickRun: boolean;
  /** 저장된 값이 없으면 영어다. (FR-0008-02) */
  language: Language;
};

/** 코어가 돌려주는 오류. src-tauri/crates/core/src/error.rs */
export type ApiError =
  | { code: "rejected"; reason: Rejection }
  | { code: "overlaps"; paths: string[] }
  | { code: "directoryNotFound" }
  | { code: "directoryUnavailable"; detail: string }
  | { code: "outsideDirectory" }
  | { code: "presetNotFound" }
  | { code: "planNotFound" }
  | { code: "runNotFound" }
  | { code: "invalidEdit" }
  | { code: "busy" }
  | { code: "cancelled" }
  | { code: "builtInReadOnly" }
  | { code: "invalidAlias" }
  | { code: "invalidPreset"; field: string; reason: InvalidReason }
  | { code: "invalidSettings" }
  | { code: "invalidPresetFile"; detail: string }
  | { code: "unsupportedFormat"; found: number }
  | { code: "storage"; detail: string };

export function isApiError(error: unknown): error is ApiError {
  return (
    typeof error === "object" &&
    error !== null &&
    typeof (error as { code?: unknown }).code === "string"
  );
}
