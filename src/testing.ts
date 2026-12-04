// 테스트용 데이터.

import type { DirectoryView, Preset, PresetDefaults } from "./api";

export const builtInPreset: Preset = {
  id: "builtin:downloads",
  name: "다운로드 정리",
  description: "",
  builtIn: true,
  dedupe: { keep: "oldest", minSizeBytes: 0, removal: { kind: "trash" } },
  versions: null,
  classify: null,
};

export const userPreset: Preset = {
  id: "p1",
  name: "내 프리셋",
  description: "",
  builtIn: false,
  dedupe: { keep: "oldest", minSizeBytes: 0, removal: { kind: "trash" } },
  versions: null,
  classify: null,
};

export const defaults: PresetDefaults = {
  dedupe: { keep: "oldest", minSizeBytes: 0, removal: { kind: "trash" } },
  versions: {
    markers: {
      copyNumber: true,
      versionSuffix: true,
      copyLabel: true,
      dateSuffix: false,
      statusSuffix: [],
      custom: [],
    },
    keepPrevious: 0,
    archiveFolder: "_이전 버전",
    removal: "archive",
    stripMarkerFromLatest: false,
  },
  classify: {
    rules: [],
    categories: [{ name: "문서", extensions: ["pdf"] }],
    unmatched: { kind: "leave" },
    onConflict: "rename",
    dateSource: "modified",
    skipRecentMinutes: 0,
  },
  variables: ["연도", "월"],
};

export function directory(change: Partial<DirectoryView> = {}): DirectoryView {
  return {
    id: "d1",
    path: "/Users/me/Downloads",
    alias: "다운로드",
    presetId: null,
    includeSubdirs: false,
    status: "ok",
    lastRun: null,
    ...change,
  };
}
