import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import * as api from "../api";
import { setLanguage } from "../i18n";
import { builtInPreset, directory, koreanLeft, mockedData } from "../testing";
import { DirectoriesPage } from "./DirectoriesPage";

vi.mock("../api", async (importOriginal) => ({
  isApiError: (await importOriginal<typeof api>()).isApiError,
  listDirectories: vi.fn(),
  getSettings: vi.fn(),
  suggestDirectories: vi.fn(),
  listPresets: vi.fn(),
  pickDirectory: vi.fn(),
  addDirectory: vi.fn(),
  updateDirectory: vi.fn(),
  removeDirectory: vi.fn(),
  directoryStats: vi.fn(),
  revealDirectory: vi.fn(),
  onPathsDropped: vi.fn(),
}));

const mock = vi.mocked(api);
const onOpen = vi.fn();
const onClean = vi.fn();
const onShowRun = vi.fn();
let dropPaths: (paths: string[]) => void;

beforeEach(() => {
  mock.listDirectories.mockResolvedValue([]);
  mock.getSettings.mockResolvedValue({
    historyRetention: { days: 30, minRuns: 100 },
    quickRun: false,
    language: "ko",
  });
  mock.suggestDirectories.mockResolvedValue([]);
  mock.listPresets.mockResolvedValue([builtInPreset]);
  mock.directoryStats.mockResolvedValue({ files: 1284, bytes: 1536 });
  mock.updateDirectory.mockResolvedValue(directory());
  mock.removeDirectory.mockResolvedValue();
  mock.onPathsDropped.mockImplementation((handler) => {
    dropPaths = handler;
    return () => {};
  });
});

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

test("빈 상태에서 추천 디렉터리를 눌러 추가한다", async () => {
  mock.suggestDirectories.mockResolvedValue(["/Users/me/Downloads"]);
  mock.addDirectory.mockResolvedValue(directory());

  render(
    <DirectoriesPage onOpen={onOpen} onClean={onClean} onShowRun={onShowRun} />,
  );
  expect(await screen.findByText("정리할 디렉터리를 추가하세요.")).toBeTruthy();
  mock.listDirectories.mockResolvedValue([directory()]);
  fireEvent.click(
    screen.getByRole("button", { name: "+ /Users/me/Downloads" }),
  );

  expect(await screen.findByRole("button", { name: "다운로드" })).toBeTruthy();
  expect(mock.addDirectory).toHaveBeenCalledWith("/Users/me/Downloads", false);
});

test("등록된 디렉터리의 경로와 파일 수·용량을 표시한다", async () => {
  mock.listDirectories.mockResolvedValue([directory({ includeSubdirs: true })]);

  render(
    <DirectoriesPage onOpen={onOpen} onClean={onClean} onShowRun={onShowRun} />,
  );

  expect(await screen.findByText("/Users/me/Downloads")).toBeTruthy();
  expect(
    await screen.findByText("파일 1,284개 · 1.5KB · 하위 폴더 포함"),
  ).toBeTruthy();
});

test("경로가 없는 디렉터리는 오류 상태로 표시하고 집계하지 않는다", async () => {
  mock.listDirectories.mockResolvedValue([directory({ status: "missing" })]);

  render(
    <DirectoriesPage onOpen={onOpen} onClean={onClean} onShowRun={onShowRun} />,
  );

  expect(await screen.findByText("경로 없음")).toBeTruthy();
  expect(mock.directoryStats).not.toHaveBeenCalled();
  expect(
    screen.getByRole<HTMLButtonElement>("button", { name: "탐색기에서 열기" })
      .disabled,
  ).toBe(true);
});

test("등록할 수 없는 경로는 사유를 알린다", async () => {
  mock.pickDirectory.mockResolvedValue("/System");
  mock.addDirectory.mockRejectedValue({
    code: "rejected",
    reason: "systemDirectory",
  });

  render(
    <DirectoriesPage onOpen={onOpen} onClean={onClean} onShowRun={onShowRun} />,
  );
  fireEvent.click(
    await screen.findByRole("button", { name: "+ 디렉터리 추가" }),
  );

  expect((await screen.findByRole("alert")).textContent).toBe(
    "/System — 시스템 디렉터리는 등록할 수 없습니다.",
  );
});

test("폴더 선택을 취소하면 아무것도 추가하지 않는다", async () => {
  mock.pickDirectory.mockResolvedValue(null);

  render(
    <DirectoriesPage onOpen={onOpen} onClean={onClean} onShowRun={onShowRun} />,
  );
  fireEvent.click(
    await screen.findByRole("button", { name: "+ 디렉터리 추가" }),
  );

  await waitFor(() => expect(mock.pickDirectory).toHaveBeenCalled());
  expect(mock.addDirectory).not.toHaveBeenCalled();
});

test("포함 관계인 디렉터리는 확인을 받은 뒤에만 추가한다", async () => {
  mock.listDirectories.mockResolvedValue([directory()]);
  mock.pickDirectory.mockResolvedValue("/Users/me/Downloads/sub");
  mock.addDirectory
    .mockRejectedValueOnce({ code: "overlaps", paths: ["/Users/me/Downloads"] })
    .mockResolvedValueOnce(directory({ id: "d2" }));

  render(
    <DirectoriesPage onOpen={onOpen} onClean={onClean} onShowRun={onShowRun} />,
  );
  fireEvent.click(
    await screen.findByRole("button", { name: "+ 디렉터리 추가" }),
  );

  const dialog = await screen.findByRole("dialog");
  expect(within(dialog).getByText("/Users/me/Downloads")).toBeTruthy();
  expect(mock.addDirectory).toHaveBeenCalledTimes(1);

  fireEvent.click(within(dialog).getByRole("button", { name: "그래도 추가" }));

  await waitFor(() =>
    expect(mock.addDirectory).toHaveBeenLastCalledWith(
      "/Users/me/Downloads/sub",
      true,
    ),
  );
});

test("창에 끌어다 놓은 폴더를 추가한다", async () => {
  mock.addDirectory.mockResolvedValue(directory());

  render(
    <DirectoriesPage onOpen={onOpen} onClean={onClean} onShowRun={onShowRun} />,
  );
  await screen.findByText("정리할 디렉터리를 추가하세요.");
  dropPaths(["/Users/me/work"]);

  await waitFor(() =>
    expect(mock.addDirectory).toHaveBeenCalledWith("/Users/me/work", false),
  );
});

test("프리셋을 연결한다", async () => {
  mock.listDirectories.mockResolvedValue([directory()]);

  render(
    <DirectoriesPage onOpen={onOpen} onClean={onClean} onShowRun={onShowRun} />,
  );
  fireEvent.change(await screen.findByRole("combobox"), {
    target: { value: "builtin:downloads" },
  });

  await waitFor(() =>
    expect(mock.updateDirectory).toHaveBeenCalledWith("d1", {
      alias: "다운로드",
      presetId: "builtin:downloads",
      includeSubdirs: false,
    }),
  );
});

test("이름을 바꾼다", async () => {
  mock.listDirectories.mockResolvedValue([directory()]);

  render(
    <DirectoriesPage onOpen={onOpen} onClean={onClean} onShowRun={onShowRun} />,
  );
  fireEvent.click(await screen.findByRole("button", { name: "이름 바꾸기" }));
  const input = screen.getByRole("textbox", { name: "표시 이름" });
  fireEvent.change(input, { target: { value: "받은 파일" } });
  fireEvent.submit(input.closest("form")!);

  await waitFor(() =>
    expect(mock.updateDirectory).toHaveBeenCalledWith(
      "d1",
      expect.objectContaining({ alias: "받은 파일" }),
    ),
  );
});

test("제거는 파일을 그대로 둔다고 알리고 확인을 받는다", async () => {
  mock.listDirectories.mockResolvedValue([directory()]);

  render(
    <DirectoriesPage onOpen={onOpen} onClean={onClean} onShowRun={onShowRun} />,
  );
  fireEvent.click(
    await screen.findByRole("button", { name: "리스트에서 제거" }),
  );

  const dialog = screen.getByRole("dialog");
  expect(
    within(dialog).getByText("실제 폴더와 파일은 그대로 둡니다."),
  ).toBeTruthy();
  expect(mock.removeDirectory).not.toHaveBeenCalled();

  fireEvent.click(within(dialog).getByRole("button", { name: "취소" }));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(mock.removeDirectory).not.toHaveBeenCalled();

  fireEvent.click(screen.getByRole("button", { name: "리스트에서 제거" }));
  fireEvent.click(
    within(screen.getByRole("dialog")).getByRole("button", {
      name: "리스트에서 제거",
    }),
  );
  await waitFor(() => expect(mock.removeDirectory).toHaveBeenCalledWith("d1"));
});

test("디렉터리 이름을 누르면 내용 보기를 연다", async () => {
  const downloads = directory();
  mock.listDirectories.mockResolvedValue([downloads]);

  render(
    <DirectoriesPage onOpen={onOpen} onClean={onClean} onShowRun={onShowRun} />,
  );
  fireEvent.click(await screen.findByRole("button", { name: "다운로드" }));

  expect(onOpen).toHaveBeenCalledWith(downloads);
});

test("읽을 수 없는 디렉터리는 내용 보기를 열 수 없다", async () => {
  mock.listDirectories.mockResolvedValue([directory({ status: "missing" })]);

  render(
    <DirectoriesPage onOpen={onOpen} onClean={onClean} onShowRun={onShowRun} />,
  );

  expect(await screen.findByText("다운로드")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "다운로드" })).toBeNull();
});

test("프리셋이 없으면 정리를 시작할 수 없다", async () => {
  mock.listDirectories.mockResolvedValue([directory()]);

  render(
    <DirectoriesPage onOpen={onOpen} onClean={onClean} onShowRun={onShowRun} />,
  );

  const button = await screen.findByRole<HTMLButtonElement>("button", {
    name: "다운로드 정리",
  });
  expect(button.disabled).toBe(true);
  expect(button.title).toBe("프리셋을 먼저 연결하세요");
});

test("프리셋이 연결된 디렉터리는 정리를 시작한다", async () => {
  const downloads = directory({ presetId: "builtin:downloads" });
  mock.listDirectories.mockResolvedValue([downloads]);

  render(
    <DirectoriesPage onOpen={onOpen} onClean={onClean} onShowRun={onShowRun} />,
  );
  fireEvent.click(await screen.findByRole("button", { name: "다운로드 정리" }));

  expect(onClean).toHaveBeenCalledWith([downloads.id]);
});

test("마지막 실행 요약을 보여주고 누르면 그 실행의 이력을 연다", async () => {
  mock.listDirectories.mockResolvedValue([
    directory({
      lastRun: {
        runId: "r1",
        finishedMs: new Date(2026, 11, 3, 18, 20).getTime(),
        summary: { done: 42, skipped: 0, failed: 0, reclaimedBytes: 1536 },
        undone: "no",
      },
    }),
  ]);

  render(
    <DirectoriesPage onOpen={onOpen} onClean={onClean} onShowRun={onShowRun} />,
  );
  fireEvent.click(
    await screen.findByRole("button", {
      name: "마지막 실행: 2026-12-03 18:20 · 42건 정리 · 1.5KB 확보",
    }),
  );

  expect(onShowRun).toHaveBeenCalledWith("r1");
});

test("되돌린 실행은 마지막 실행 요약에 되돌렸다고 표시한다", async () => {
  const lastRun = {
    runId: "r1",
    finishedMs: new Date(2026, 11, 3, 18, 20).getTime(),
    summary: { done: 3, skipped: 0, failed: 0, reclaimedBytes: 0 },
  };
  mock.listDirectories.mockResolvedValue([
    directory({ lastRun: { ...lastRun, undone: "all" } }),
    directory({
      id: "d2",
      alias: "작업물",
      lastRun: { ...lastRun, undone: "partly" },
    }),
  ]);

  render(
    <DirectoriesPage onOpen={onOpen} onClean={onClean} onShowRun={onShowRun} />,
  );

  expect(
    await screen.findByRole("button", {
      name: "마지막 실행: 2026-12-03 18:20 · 3건 정리 · 되돌림",
    }),
  ).toBeTruthy();
  expect(
    screen.getByRole("button", {
      name: "마지막 실행: 2026-12-03 18:20 · 3건 정리 · 일부 되돌림",
    }),
  ).toBeTruthy();
});

test("실행한 적이 없으면 없다고 표시한다", async () => {
  mock.listDirectories.mockResolvedValue([directory()]);
  render(
    <DirectoriesPage onOpen={onOpen} onClean={onClean} onShowRun={onShowRun} />,
  );
  expect(await screen.findByText("마지막 실행: 없음")).toBeTruthy();
});

/** 정리할 수 있는 둘, 프리셋이 없는 하나, 읽을 수 없는 하나. */
const mixed = () => [
  directory({ id: "d1", alias: "다운로드", presetId: "builtin:downloads" }),
  directory({ id: "d2", alias: "작업 폴더", presetId: "builtin:downloads" }),
  directory({ id: "d3", alias: "사진", presetId: null }),
  directory({
    id: "d4",
    alias: "외장 백업",
    presetId: "builtin:downloads",
    status: "missing",
  }),
];

test("전체 정리는 실행할 수 있는 디렉터리만 넘긴다", async () => {
  mock.listDirectories.mockResolvedValue(mixed());
  render(
    <DirectoriesPage onOpen={onOpen} onClean={onClean} onShowRun={onShowRun} />,
  );

  fireEvent.click(await screen.findByRole("button", { name: "전체 정리" }));

  expect(onClean).toHaveBeenCalledWith(["d1", "d2"]);
});

test("실행할 수 있는 디렉터리가 없으면 전체 정리를 누를 수 없다", async () => {
  mock.listDirectories.mockResolvedValue([directory()]);
  render(
    <DirectoriesPage onOpen={onOpen} onClean={onClean} onShowRun={onShowRun} />,
  );

  const button = await screen.findByRole<HTMLButtonElement>("button", {
    name: "전체 정리",
  });
  await screen.findByText("다운로드");
  expect(button.disabled).toBe(true);
});

test("여러 디렉터리를 골라 한 번에 정리한다", async () => {
  mock.listDirectories.mockResolvedValue(mixed());
  render(
    <DirectoriesPage onOpen={onOpen} onClean={onClean} onShowRun={onShowRun} />,
  );
  const check = (alias: string) =>
    screen.getByRole<HTMLInputElement>("checkbox", { name: `${alias} 선택` });

  await screen.findByText("작업 폴더");
  expect(screen.queryByRole("button", { name: /선택 정리/ })).toBeNull();
  // 프리셋이 없거나 읽을 수 없는 디렉터리는 고를 수 없다.
  expect(check("사진").disabled).toBe(true);
  expect(check("외장 백업").disabled).toBe(true);

  fireEvent.click(check("작업 폴더"));
  fireEvent.click(check("다운로드"));
  fireEvent.click(screen.getByRole("button", { name: "선택 정리 (2)" }));

  // 고른 순서가 아니라 리스트 순서로 넘긴다.
  expect(onClean).toHaveBeenCalledWith(["d1", "d2"]);

  fireEvent.click(check("다운로드"));
  expect(screen.getByRole("button", { name: "선택 정리 (1)" })).toBeTruthy();
});

test("빠른 실행은 설정에서 켰을 때만 보이고 확인을 받은 뒤 시작한다", async () => {
  mock.listDirectories.mockResolvedValue([
    directory({ presetId: "builtin:downloads" }),
  ]);
  const first = render(
    <DirectoriesPage onOpen={onOpen} onClean={onClean} onShowRun={onShowRun} />,
  );
  await screen.findByRole("button", { name: "전체 정리" });
  await waitFor(() => expect(mock.getSettings).toHaveBeenCalled());
  expect(screen.queryByRole("button", { name: /빠른 실행/ })).toBeNull();
  first.unmount();

  mock.getSettings.mockResolvedValue({
    historyRetention: { days: 30, minRuns: 100 },
    quickRun: true,
    language: "ko",
  });
  render(
    <DirectoriesPage onOpen={onOpen} onClean={onClean} onShowRun={onShowRun} />,
  );
  fireEvent.click(await screen.findByRole("button", { name: "빠른 실행 (1)" }));

  // 누르는 것만으로는 시작하지 않는다.
  expect(onClean).not.toHaveBeenCalled();
  const dialog = screen.getByRole("dialog", {
    name: "미리보기 없이 바로 실행할까요?",
  });
  fireEvent.click(within(dialog).getByRole("button", { name: "취소" }));
  expect(onClean).not.toHaveBeenCalled();

  fireEvent.click(screen.getByRole("button", { name: "빠른 실행 (1)" }));
  fireEvent.click(screen.getByRole("button", { name: "바로 실행" }));
  expect(onClean).toHaveBeenCalledWith(["d1"], true);
});

test("영어에서는 디렉터리 목록에 한국어 문구가 없다", async () => {
  setLanguage("en");
  mock.listDirectories.mockResolvedValue([
    directory({ presetId: "builtin:downloads" }),
    directory({ id: "d2", path: "/Users/me/Gone", status: "missing" }),
  ]);
  mock.getSettings.mockResolvedValue({
    historyRetention: { days: 30, minRuns: 100 },
    quickRun: true,
    language: "en",
  });
  render(
    <DirectoriesPage onOpen={onOpen} onClean={onClean} onShowRun={onShowRun} />,
  );

  expect(
    await screen.findByRole("button", { name: "Quick run (1)" }),
  ).toBeTruthy();
  expect(screen.getByText("Path not found")).toBeTruthy();
  await screen.findByText("1,284 files · 1.5KB");
  expect(koreanLeft(await mockedData(mock))).toEqual([]);
});
