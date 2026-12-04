import { expect, test } from "vitest";
import type { JournalEntry, Run, RunReport } from "./api";
import { formatDuration } from "./format";
import { reportCsv, reportFileName, reportText } from "./report";

const run: Run = {
  id: "r1",
  startedMs: new Date(2026, 11, 4, 15, 30).getTime(),
  finishedMs: new Date(2026, 11, 4, 15, 31, 5).getTime(),
  cancelled: false,
  directories: [
    {
      directoryId: "d1",
      alias: "다운로드",
      path: "/data/dl",
      summary: { done: 2, skipped: 1, failed: 0, reclaimedBytes: 2048 },
      tasks: [
        {
          task: "dedupe",
          summary: { done: 1, skipped: 1, failed: 0, reclaimedBytes: 2048 },
        },
        {
          task: "classify",
          summary: { done: 1, skipped: 0, failed: 0, reclaimedBytes: 0 },
        },
      ],
    },
  ],
  undoable: 1,
  trashed: 1,
  undoneMs: null,
};

const entry = (
  seq: number,
  change: Partial<JournalEntry> = {},
): JournalEntry => ({
  seq,
  directoryId: "d1",
  task: "dedupe",
  action: { kind: "trash", path: "/data/dl/a (1).pdf" },
  result: { status: "done" },
  bytes: 2048,
  undone: false,
  ...change,
});

const skipped = entry(2, {
  action: { kind: "trash", path: "/data/dl/초안.docx" },
  result: { status: "skipped", reason: "changed" },
});

test("텍스트 리포트는 합계, 디렉터리별·작업별 건수, 문제와 건너뛴 디렉터리를 담는다", () => {
  const report: RunReport = {
    run,
    problems: [skipped],
    skipped: [{ directoryId: "d2", alias: "외장 백업", reason: "noPreset" }],
  };

  expect(reportText(report).split("\n")).toEqual([
    "정리 완료",
    "시작: 2026-12-04 15:30",
    "소요 시간 1분 5초",
    "2건 정리 · 건너뜀 1 · 2.0KB 확보",
    "",
    "다운로드 (/data/dl)",
    "  2건 정리 · 건너뜀 1 · 2.0KB 확보",
    "  - 중복 파일 제거: 1건 정리 · 건너뜀 1 · 2.0KB 확보",
    "  - 자동 분류: 1건 정리",
    "",
    "건너뛴 디렉터리",
    "  외장 백업 — 건너뜀: 프리셋 없음",
    "",
    "문제 항목",
    "  [건너뜀] /data/dl/초안.docx — 스캔 이후 파일이 변경됨",
    "",
  ]);
});

test("취소된 실행은 리포트에 중단됐다고 적는다", () => {
  const text = reportText({
    run: { ...run, cancelled: true },
    problems: [],
    skipped: [],
  });

  expect(text.startsWith("정리 중단됨\n")).toBe(true);
  expect(text).toContain("중간에 취소됨");
});

test("CSV는 수행한 변경을 한 줄씩 담고 폴더 생성은 뺀다", () => {
  const csv = reportCsv(run, [
    entry(1),
    skipped,
    entry(3, {
      task: "classify",
      action: { kind: "createDir", path: "/data/dl/문서" },
      bytes: 0,
    }),
    entry(4, {
      task: "classify",
      action: {
        kind: "move",
        from: "/data/dl/보고서, 최종.pdf",
        to: "/data/dl/문서/보고서, 최종.pdf",
      },
      bytes: 10,
    }),
  ]);

  expect(csv.startsWith("\uFEFF")).toBe(true);
  expect(csv.slice(1).split("\r\n")).toEqual([
    "디렉터리,작업,동작,결과,사유,원래 경로,옮긴 경로,크기(바이트)",
    "다운로드,중복 파일 제거,휴지통,완료,,/data/dl/a (1).pdf,,2048",
    "다운로드,중복 파일 제거,휴지통,건너뜀,스캔 이후 파일이 변경됨,/data/dl/초안.docx,,2048",
    '다운로드,자동 분류,이동,완료,,"/data/dl/보고서, 최종.pdf","/data/dl/문서/보고서, 최종.pdf",10',
    "",
  ]);
});

test("수식으로 읽힐 수 있는 값과 따옴표는 글자로 읽히게 한다", () => {
  const csv = reportCsv({ ...run, directories: [] }, [
    entry(1, {
      directoryId: "=cmd()",
      result: { status: "failed", detail: '+bad "quote"' },
    }),
  ]);

  const line = csv.split("\r\n")[1];
  expect(line.startsWith("'=cmd(),")).toBe(true);
  expect(line).toContain(`"'+bad ""quote"""`);
});

test("리포트 파일 이름에 실행을 시작한 시각을 넣는다", () => {
  expect(reportFileName(run, "csv")).toBe("청소-리포트-20261204-1530.csv");
});

test("소요 시간은 초 또는 분과 초로 보여준다", () => {
  expect(formatDuration(400)).toBe("0초");
  expect(formatDuration(12_300)).toBe("12초");
  expect(formatDuration(120_000)).toBe("2분");
  expect(formatDuration(185_000)).toBe("3분 5초");
});
