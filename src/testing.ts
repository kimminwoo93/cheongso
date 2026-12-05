// 테스트용 데이터.

import { vi } from "vitest";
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

/** 모의 API가 지금까지 돌려준 값 전부. */
export async function mockedData(api: object): Promise<unknown[]> {
  const results = Object.values(api)
    .filter((member) => vi.isMockFunction(member))
    .flatMap((member) => member.mock.results)
    .filter((result) => result.type === "return")
    .map((result) => Promise.resolve(result.value).catch(() => null));
  return Promise.all(results);
}

/**
 * 화면에 남아 있는 한글. 영어 화면에 한국어 문구가 섞였는지 볼 때 쓴다.
 * 보이는 글자와 화면 낭독기용 이름, 입력란의 값을 모두 본다.
 * `data`(테스트 데이터)에 든 한글은 사용자가 넣은 이름이나 파일 이름이므로 뺀다.
 */
export function koreanLeft(...data: unknown[]): string[] {
  const korean = /[가-힣]+/g;
  const known = [...new Set(JSON.stringify(data).match(korean) ?? [])].sort(
    (a, b) => b.length - a.length,
  );
  const shown = [document.body.textContent ?? ""];
  for (const element of document.body.querySelectorAll("*")) {
    for (const name of ["aria-label", "title", "placeholder", "alt"])
      shown.push(element.getAttribute(name) ?? "");
    if (
      element instanceof HTMLInputElement ||
      element instanceof HTMLTextAreaElement
    )
      shown.push(element.value);
  }
  let text = shown.join("\n");
  for (const word of known) text = text.split(word).join(" ");
  return text.match(korean) ?? [];
}
