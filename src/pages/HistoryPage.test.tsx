import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import * as api from "../api";
import { setLanguage } from "../i18n";
import { koreanLeft, mockedData } from "../testing";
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
        tasks: [],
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

test("휴지통으로 보낸 파일이 있으면 되돌린 실행도 일부 되돌림으로 표시한다", async () => {
  mock.listHistory.mockResolvedValue([
    run("r1", { undoable: 0, trashed: 2, undoneMs: 9 }),
    run("r2", { undoable: 0, trashed: 0, undoneMs: 9 }),
  ]);
  render(<HistoryPage />);

  expect(await screen.findByText("일부 되돌림")).toBeTruthy();
  expect(screen.getByText("되돌림")).toBeTruthy();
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

test("여러 디렉터리를 정리한 실행은 디렉터리 하나만 되돌릴 수 있다", async () => {
  const [downloads] = run("r1").directories;
  const work = { ...downloads, directoryId: "d2", alias: "작업 폴더" };
  const trashedOnly = { ...downloads, directoryId: "d3", alias: "사진" };
  const batch = run("r1", {
    directories: [downloads, work, trashedOnly],
    undoable: 2,
  });
  mock.listHistory.mockResolvedValue([batch]);
  mock.historyEntries.mockResolvedValue([
    moved(1, "a.txt"),
    { ...moved(2, "b.txt"), directoryId: "d2" },
    {
      ...moved(3, "c.txt"),
      directoryId: "d3",
      action: { kind: "trash", path: "/data/photo/c.txt" },
    },
  ]);
  mock.undoRun.mockResolvedValue({
    run: { ...batch, undoable: 1, undoneMs: 9 },
    restored: 1,
    problems: [],
  });
  render(<HistoryPage />);

  // 휴지통으로만 보낸 디렉터리는 되돌릴 것이 없다.
  const photo = await screen.findByRole<HTMLButtonElement>("button", {
    name: "사진만 되돌리기",
  });
  await waitFor(() => expect(photo.disabled).toBe(true));

  fireEvent.click(screen.getByRole("button", { name: "작업 폴더만 되돌리기" }));
  expect(
    screen.getByText("작업 폴더의 변경을 원래 위치로 되돌릴까요?"),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "되돌리기" }));

  expect(
    await screen.findByText("1건을 원래 위치로 되돌렸습니다."),
  ).toBeTruthy();
  expect(mock.undoRun).toHaveBeenCalledWith("r1", "d2", expect.any(Function));
});

test("영어에서는 이력 화면에 한국어 문구가 없다", async () => {
  setLanguage("en");
  render(<HistoryPage />);

  expect(await screen.findByRole("button", { name: "Undo all" })).toBeTruthy();
  expect(await screen.findByText(/^\/data\/dl\/b\.txt → /)).toBeTruthy();
  expect(screen.getByText("2 done · 0 skipped · 0 failed")).toBeTruthy();
  expect(koreanLeft(await mockedData(mock))).toEqual([]);
});
