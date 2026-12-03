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

export type DirectoryView = Directory & { status: DirectoryStatus };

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
  };
  keepPrevious: number;
  archiveFolder: string;
  removal: "archive" | "trash";
  stripMarkerFromLatest: boolean;
};

export type NameMatch = "contains" | "startsWith" | "endsWith";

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
  dateSource: "modified" | "created";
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
  | "invalidRange";

/** 코어가 돌려주는 오류. src-tauri/crates/core/src/error.rs */
export type ApiError =
  | { code: "rejected"; reason: Rejection }
  | { code: "overlaps"; paths: string[] }
  | { code: "directoryNotFound" }
  | { code: "directoryUnavailable"; detail: string }
  | { code: "outsideDirectory" }
  | { code: "presetNotFound" }
  | { code: "builtInReadOnly" }
  | { code: "invalidAlias" }
  | { code: "invalidPreset"; field: string; reason: InvalidReason }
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
