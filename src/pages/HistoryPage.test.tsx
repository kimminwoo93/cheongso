import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import * as api from "../api";
import type { JournalEntry, Run } from "../api";
import { HistoryPage } from "./HistoryPage";

vi.mock("../api", async (importOriginal) => ({
  isApiError: (await importOriginal<typeof api>()).isApiError,
  listHistory: vi.fn(),
  historyEntries: vi.fn(),
  undoRun: vi.fn(),
}));

const mock = vi.mocked(api);

function run(id: string, change: Partial<Run> = {}): Run {
  return {
    id,
    startedMs: new Date(2026, 11, 3, 18, 20).getTime(),
    finishedMs: 1,
    cancelled: false,
    directories: [
      {
        directoryId: "d1",
        alias: "다운로드",
        path: "/data/dl",
        summary: { done: 2, skipped: 0, failed: 0, reclaimedBytes: 0 },
      },
    ],
    undoable: 2,
    trashed: 0,
    undoneMs: null,
    ...change,
  };
}

const moved = (seq: number, name: string, undone = false): JournalEntry => ({
  seq,
  directoryId: "d1",
  task: "dedupe",
  action: {
    kind: "move",
    from: `/data/dl/${name}`,
    to: `/data/dl/_중복/${name}`,
  },
  result: { status: "done" },
  bytes: 10,
  undone,
});

const createdDir: JournalEntry = {
  seq: 1,
  directoryId: "d1",
  task: "dedupe",
  action: { kind: "createDir", path: "/data/dl/_중복" },
  result: { status: "done" },
  bytes: 0,
  undone: false,
};

beforeEach(() => {
  mock.listHistory.mockResolvedValue([run("r1")]);
  mock.historyEntries.mockResolvedValue([
    createdDir,
    moved(2, "b.txt"),
    moved(3, "c.txt"),
  ]);
});

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

test("이력이 없으면 빈 상태를 보여준다", async () => {
  mock.listHistory.mockResolvedValue([]);
  render(<HistoryPage />);
  expect(await screen.findByText("아직 실행한 정리가 없습니다.")).toBeTruthy();
});

test("가장 최근 실행을 선택해 변경 항목을 보여준다", async () => {
  render(<HistoryPage />);

  expect(
    await screen.findByText("/data/dl/b.txt → /data/dl/_중복/b.txt"),
  ).toBeTruthy();
  expect(mock.historyEntries).toHaveBeenCalledWith("r1");
  expect(screen.getByText("다운로드 · 2건")).toBeTruthy();
  expect(screen.getByText("2건 정리 · 0건 건너뜀 · 0건 실패")).toBeTruthy();
  // 폴더 생성은 목록에 보이지 않는다.
  expect(screen.queryByText("/data/dl/_중복")).toBeNull();
});

test("지정한 실행을 처음부터 선택한다", async () => {
  mock.listHistory.mockResolvedValue([run("r1"), run("r2")]);
  render(<HistoryPage initialRunId="r2" />);
  await screen.findByText("/data/dl/b.txt → /data/dl/_중복/b.txt");
  expect(mock.historyEntries).toHaveBeenCalledWith("r2");
});

test("되돌리기는 확인을 거친 뒤 실행하고 결과를 알린다", async () => {
  mock.undoRun.mockResolvedValue({
    run: run("r1", { undoable: 0, undoneMs: 9 }),
    restored: 2,
    problems: [],
  });
  render(<HistoryPage />);

  fireEvent.click(await screen.findByRole("button", { name: "전체 되돌리기" }));
  expect(mock.undoRun).not.toHaveBeenCalled();
  expect(screen.getByText("2건을 원래 위치로 되돌릴까요?")).toBeTruthy();

  mock.historyEntries.mockResolvedValue([
    moved(2, "b.txt", true),
    moved(3, "c.txt", true),
  ]);
  fireEvent.click(screen.getByRole("button", { name: "되돌리기" }));

  expect(
    await screen.findByText("2건을 원래 위치로 되돌렸습니다."),
  ).toBeTruthy();
  expect(mock.undoRun).toHaveBeenCalledWith("r1", null, expect.any(Function));
  expect(screen.getAllByText("되돌림").length).toBeGreaterThanOrEqual(2);
  const button = screen.getByRole<HTMLButtonElement>("button", {
    name: "전체 되돌리기",
  });
  expect(button.disabled).toBe(true);
});

test("휴지통으로만 보낸 실행은 되돌릴 수 없다", async () => {
  mock.listHistory.mockResolvedValue([run("r1", { undoable: 0, trashed: 2 })]);
  mock.historyEntries.mockResolvedValue([
    {
      ...moved(1, "b.txt"),
      action: { kind: "trash", path: "/data/dl/b.txt" },
    },
  ]);
  render(<HistoryPage />);

  await screen.findByText("/data/dl/b.txt");
  const button = screen.getByRole<HTMLButtonElement>("button", {
    name: "전체 되돌리기",
  });
  expect(button.disabled).toBe(true);
});

test("이력을 읽지 못하면 오류를 보여준다", async () => {
  mock.listHistory.mockRejectedValue({ code: "storage", detail: "x" });
  render(<HistoryPage />);
  expect(await screen.findByRole("alert")).toBeTruthy();
});
