// 언어 선택과, 지금 언어의 문자열. (PRD-0008)
//
// 화면 코드는 `strings`만 쓴다. 언어별 분기를 화면에 두지 않는다. (NFR-0008-04)

import type { ApiError, Language } from "../api/types";
import { en } from "./en";
import { ko } from "./ko";
import type { Strings } from "./ko";

export type { Language, Strings };

/** 고를 수 있는 언어. 이름은 그 언어로 적어, 지금 언어를 읽지 못해도 고를 수 있다. (FR-0008-01) */
export const LANGUAGES: { id: Language; name: string }[] = [
  { id: "en", name: "English" },
  { id: "ko", name: "한국어" },
];

/** 저장된 언어가 없거나 설정을 읽지 못했을 때의 언어. (FR-0008-02, NFR-0008-03) */
export const DEFAULT_LANGUAGE: Language = "en";

const catalogs: Record<Language, Strings> = { en, ko };

let current: Language = DEFAULT_LANGUAGE;
const listeners = new Set<() => void>();

export function getLanguage(): Language {
  return current;
}

/** 언어를 바꾼다. 듣고 있는 화면이 다시 그려진다. (FR-0008-03) */
export function setLanguage(language: Language) {
  if (!(language in catalogs) || language === current) return;
  current = language;
  if (typeof document !== "undefined") {
    document.documentElement.lang = language;
    document.title = catalogs[language].appName;
  }
  for (const listener of listeners) listener();
}

/** `useSyncExternalStore`에 넘길 구독 함수. */
export function subscribeLanguage(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

type Branch = Record<string, unknown>;

const isBranch = (value: unknown): value is Branch =>
  typeof value === "object" && value !== null && !Array.isArray(value);

const views = new Map<string, object>();

/**
 * 목록의 한 갈래를 가리키는 창. 읽을 때마다 지금 언어의 목록에서 찾는다.
 * 그래서 모듈 맨 위에서 `const t = strings.clean`처럼 잡아 둬도 언어를 바꾸면 따라 바뀐다.
 * 글자와 함수, 배열은 읽는 순간의 값이므로 모듈 맨 위에 잡아 두지 않는다.
 */
function view(path: string[]): object {
  const id = path.join(".");
  const made = views.get(id);
  if (made !== undefined) return made;

  const branch = () =>
    path.reduce<Branch>((node, key) => node[key] as Branch, catalogs[current]);
  const created = new Proxy(
    {},
    {
      get(_, key) {
        if (typeof key !== "string") return undefined;
        const value = branch()[key];
        return isBranch(value) ? view([...path, key]) : value;
      },
      has: (_, key) => key in branch(),
      ownKeys: () => Reflect.ownKeys(branch()),
      getOwnPropertyDescriptor(_, key) {
        const found = Reflect.getOwnPropertyDescriptor(branch(), key);
        return found && { ...found, configurable: true };
      },
    },
  );
  views.set(id, created);
  return created;
}

/** 지금 언어의 문자열. */
export const strings = view([]) as Strings;

/** `classify.rules[2].target` 같은 필드 경로를 사람이 읽을 위치로 바꾼다. */
export function describeField(field: string): string {
  const s = strings;
  const at = s.errors.field;
  const index = /\[(\d+)\]/.exec(field)?.[1];
  const position =
    index === undefined ? "" : at.position(String(Number(index) + 1));
  if (field === "name") return s.presets.name;
  if (field.startsWith("dedupe"))
    return `${s.dedupe.title} › ${s.dedupe.archiveFolder}`;
  if (field.startsWith("versions.markers.custom"))
    return `${s.versions.title} › ${at.customPattern(position)}`;
  if (field.startsWith("versions"))
    return `${s.versions.title} › ${s.versions.archiveFolder}`;
  if (field.startsWith("classify.categories"))
    return `${s.classify.title} › ${s.classify.categories}${position}`;
  if (field.startsWith("classify.unmatched"))
    return `${s.classify.title} › ${s.classify.unmatchedFolder}`;
  if (field.endsWith(".target"))
    return `${s.classify.title} › ${at.rule(position)} › ${s.classify.target}`;
  if (field.startsWith("classify.rules"))
    return `${s.classify.title} › ${at.rule(position)} › ${at.conditions}`;
  return field;
}

export function describeError(error: unknown): string {
  const e = error as ApiError;
  const t = strings.errors;
  switch (e?.code) {
    case "rejected":
      return t.rejection[e.reason];
    case "overlaps":
      return strings.directories.overlapTitle;
    case "directoryNotFound":
      return t.directoryNotFound;
    case "directoryUnavailable":
      return t.directoryUnavailable(e.detail);
    case "outsideDirectory":
      return t.outsideDirectory;
    case "planNotFound":
      return t.planNotFound;
    case "runNotFound":
      return t.runNotFound;
    case "invalidEdit":
      return t.invalidEdit;
    case "busy":
      return t.busy;
    case "cancelled":
      return t.cancelled;
    case "presetNotFound":
      return t.presetNotFound;
    case "builtInReadOnly":
      return strings.presets.builtInHint;
    case "invalidAlias":
      return t.invalidAlias;
    case "invalidPreset":
      return `${describeField(e.field)}: ${t.invalidReason[e.reason]}`;
    case "invalidSettings":
      return t.invalidSettings;
    case "invalidPresetFile":
      return t.invalidPresetFile;
    case "unsupportedFormat":
      return t.unsupportedFormat;
    case "storage":
      return t.storage(e.detail);
    default:
      return t.unknown(String(error));
  }
}
