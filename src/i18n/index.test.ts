import { expect, test } from "vitest";
import { formatCount, formatDuration } from "../format";
import { reportFileName, taskTitle } from "../report";
import {
  DEFAULT_LANGUAGE,
  describeError,
  getLanguage,
  LANGUAGES,
  setLanguage,
  strings,
  subscribeLanguage,
} from ".";
import { en } from "./en";
import { ko } from "./ko";

/** 목록의 모든 항목을 `a.b.c` 경로와 종류로 편다. */
function shape(node: unknown, path = ""): string[] {
  if (typeof node === "object" && node !== null && !Array.isArray(node))
    return Object.entries(node).flatMap(([key, value]) =>
      shape(value, path === "" ? key : `${path}.${key}`),
    );
  const kind = Array.isArray(node) ? `array(${node.length})` : typeof node;
  return [`${path}: ${kind}`];
}

/** 목록에 든 글자 전부. 함수는 표시가 나는 인자를 넣어 불러 본다. */
function texts(node: unknown): string[] {
  if (typeof node === "string") return [node];
  if (typeof node === "function") return [String(node("2", "3", "4", "5"))];
  if (Array.isArray(node)) return node.flatMap(texts);
  if (typeof node === "object" && node !== null)
    return Object.values(node).flatMap(texts);
  return [];
}

test("기본 언어는 영어다", () => {
  expect(DEFAULT_LANGUAGE).toBe("en");
  expect(LANGUAGES.map((language) => language.name)).toEqual([
    "English",
    "한국어",
  ]);
});

test("두 언어의 목록은 같은 항목을 갖는다", () => {
  expect(shape(en)).toEqual(shape(ko));
});

test("영어 목록에는 한글이 없다", () => {
  const korean = texts(en).filter((text) =>
    // 한국어 파일 이름과 폴더 이름을 예로 드는 두 곳만 한글을 쓴다.
    /[가-힣]/.test(text.replace("복사본", "").replace("문서", "")),
  );
  expect(korean).toEqual([]);
});

test("영어 목록의 함수는 받은 값을 모두 쓴다", () => {
  // 한국어 쪽이 쓰는 인자를 영어 쪽이 빠뜨리면 숫자나 이름이 화면에서 사라진다.
  const marked = (node: unknown): string[] =>
    typeof node === "function"
      ? [String(node("«1»", "«2»", "«3»", "«4»"))]
      : typeof node === "object" && node !== null && !Array.isArray(node)
        ? Object.values(node).flatMap(marked)
        : [];
  const used = (text: string) => (text.match(/«\d»/g) ?? []).sort().join("");
  expect(marked(en).map(used)).toEqual(marked(ko).map(used));
});

test("언어를 바꾸면 미리 잡아 둔 갈래도 따라 바뀐다", () => {
  const nav = strings.nav;
  const heard: string[] = [];
  const stop = subscribeLanguage(() => heard.push(getLanguage()));

  setLanguage("en");
  expect(nav.settings).toBe("Settings");
  expect(strings.clean.execute("3")).toBe("Run 3 changes");
  expect(strings.clean.execute("1")).toBe("Run 1 change");
  expect(taskTitle.dedupe).toBe("Remove duplicates");
  expect(Object.keys(strings.dedupe.keepOptions)).toEqual(
    Object.keys(ko.dedupe.keepOptions),
  );
  expect(document.documentElement.lang).toBe("en");
  expect(document.title).toBe("Cheongso");

  setLanguage("ko");
  expect(nav.settings).toBe("설정");
  expect(strings.clean.execute("3")).toBe("3건 실행");
  expect(taskTitle.dedupe).toBe("중복 파일 제거");
  expect(document.title).toBe("청소");

  // 같은 언어를 다시 고르면 알리지 않는다.
  setLanguage("ko");
  stop();
  setLanguage("en");
  expect(heard).toEqual(["en", "ko"]);
});

test("모르는 언어는 무시한다", () => {
  setLanguage("fr" as never);
  expect(getLanguage()).toBe("ko");
  setLanguage(undefined as never);
  expect(getLanguage()).toBe("ko");
});

test("숫자와 걸린 시간, 오류, 리포트 이름은 언어를 따른다", () => {
  setLanguage("en");
  expect(formatCount(1234567)).toBe("1,234,567");
  expect(formatDuration(12_300)).toBe("12s");
  expect(formatDuration(120_000)).toBe("2m");
  expect(formatDuration(185_000)).toBe("3m 5s");
  expect(describeError({ code: "busy" })).toBe(
    "Another cleanup is in progress.",
  );
  expect(
    describeError({
      code: "invalidPreset",
      field: "classify.rules[2].target",
      reason: "unknownVariable",
    }),
  ).toBe("③ Sort into folders › Rule 3 › Target folder: Unknown variable.");
  expect(describeError("boom")).toBe("Unknown error: boom");
  const run = { startedMs: new Date(2026, 11, 4, 15, 30).getTime() };
  expect(reportFileName(run as never, "csv")).toBe(
    "cheongso-report-20261204-1530.csv",
  );

  setLanguage("ko");
  expect(formatDuration(185_000)).toBe("3분 5초");
  expect(reportFileName(run as never, "csv")).toBe(
    "청소-리포트-20261204-1530.csv",
  );
});
