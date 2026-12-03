import { expect, test } from "vitest";
import { formatBytes, splitList } from "../format";
import { describeError } from "./ko";

test("코어 오류를 사용자 문구로 바꾼다", () => {
  expect(describeError({ code: "rejected", reason: "homeDirectory" })).toBe(
    "홈 디렉터리 자체는 등록할 수 없습니다. 그 안의 폴더를 선택하세요.",
  );
  expect(
    describeError({
      code: "invalidPreset",
      field: "versions.archiveFolder",
      reason: "absolute",
    }),
  ).toBe(
    "② 파일 최신화 › 보관 폴더: 절대 경로는 쓸 수 없습니다. 대상 디렉터리 안의 폴더만 지정하세요.",
  );
  expect(describeError("boom")).toBe("알 수 없는 오류: boom");
});

test("용량과 목록 입력을 다룬다", () => {
  expect(formatBytes(0)).toBe("0B");
  expect(formatBytes(1536)).toBe("1.5KB");
  expect(formatBytes(12.3 * 1024 ** 3)).toBe("12.3GB");
  expect(formatBytes(150 * 1024 ** 2)).toBe("150MB");
  expect(splitList("pdf, .Docx ,,")).toEqual(["pdf", ".Docx"]);
});
