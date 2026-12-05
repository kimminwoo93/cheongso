import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import * as api from "../api";
import type { Entry } from "../api";
import { setLanguage } from "../i18n";
import { directory, koreanLeft, mockedData } from "../testing";
import { DirectoryBrowserPage } from "./DirectoryBrowserPage";

vi.mock("../api", () => ({
  browse: vi.fn(),
  openEntry: vi.fn(),
  revealEntry: vi.fn(),
}));

const mock = vi.mocked(api);
const onBack = vi.fn();

function entry(name: string, change: Partial<Entry> = {}): Entry {
  return {
    name,
    isFolder: false,
    extension: null,
    category: null,
    size: 0,
    modifiedMs: new Date(2026, 10, 12).getTime(),
    excluded: null,
    ...change,
  };
}

const folder = (name: string) => entry(name, { isFolder: true, size: null });

const root: Entry[] = [
  entry("b-small.pdf", { extension: "pdf", category: "문서", size: 1024 }),
  entry("a-big.dmg", {
    extension: "dmg",
    category: "설치 파일",
    size: 3 * 1024 * 1024,
    modifiedMs: new Date(2026, 10, 20).getTime(),
  }),
  entry("c-memo.xyz", { extension: "xyz", size: 10 }),
  folder("문서"),
  entry(".DS_Store", { excluded: "hidden", size: 500 }),
];

/** 화면에 보이는 행의 이름을 순서대로. */
const names = () =>
  screen
    .getAllByRole("row")
    .slice(1)
    .map((row) => row.firstElementChild!.textContent);

beforeEach(() => {
  mock.browse.mockImplementation(async (_id, location) => ({
    location,
    entries: location.length === 0 ? root : [entry("계약서.hwp")],
  }));
  mock.openEntry.mockResolvedValue();
  mock.revealEntry.mockResolvedValue();
});

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

async function open() {
  render(<DirectoryBrowserPage directory={directory()} onBack={onBack} />);
  await screen.findByText("b-small.pdf");
}

test("폴더를 먼저, 이름순으로 보여주고 제외되는 항목은 숨긴다", async () => {
  await open();

  expect(mock.browse).toHaveBeenCalledWith("d1", []);
  expect(names()).toEqual([
    "📁 문서",
    "a-big.dmg",
    "b-small.pdf",
    "c-memo.xyz",
  ]);
  const row = screen.getByText("a-big.dmg").closest('[role="row"]')!;
  expect([...row.children].slice(1, 4).map((cell) => cell.textContent)).toEqual(
    ["설치 파일", "3.0MB", "2026-11-20"],
  );
  expect(screen.getByText("XYZ")).toBeTruthy();
});

test("제외되는 파일을 뺀 요약을 보여준다", async () => {
  await open();
  expect(screen.getByText("파일 3개 · 3.0MB")).toBeTruthy();
  expect(screen.getByText("문서 1 · 설치 파일 1 · 기타 1")).toBeTruthy();
});

test("크기로 정렬하면 큰 파일이 위로 오고 다시 누르면 뒤집힌다", async () => {
  await open();

  fireEvent.click(screen.getByRole("button", { name: "크기" }));
  expect(names()).toEqual([
    "📁 문서",
    "a-big.dmg",
    "b-small.pdf",
    "c-memo.xyz",
  ]);
  expect(
    screen
      .getByRole("columnheader", { name: "크기 ▼" })
      .getAttribute("aria-sort"),
  ).toBe("descending");

  fireEvent.click(screen.getByRole("button", { name: "크기 ▼" }));
  expect(names()).toEqual([
    "📁 문서",
    "c-memo.xyz",
    "b-small.pdf",
    "a-big.dmg",
  ]);
});

test("이름으로 거른다", async () => {
  await open();

  fireEvent.change(screen.getByRole("searchbox"), { target: { value: "BIG" } });
  expect(names()).toEqual(["a-big.dmg"]);

  fireEvent.change(screen.getByRole("searchbox"), {
    target: { value: "없는" },
  });
  expect(screen.getByText("조건에 맞는 항목이 없습니다.")).toBeTruthy();
});

test("제외되는 항목 표시를 켜면 흐리게 보여준다", async () => {
  await open();
  expect(screen.queryByText(".DS_Store")).toBeNull();

  fireEvent.click(screen.getByRole("checkbox", { name: "제외되는 항목 표시" }));

  const row = screen.getByText(".DS_Store").closest('[role="row"]')!;
  expect(row.className).toContain("excluded");
  expect(row.children[1].textContent).toBe("제외 · 숨김");
});

test("하위 폴더로 들어갔다가 브레드크럼으로 돌아온다", async () => {
  await open();

  fireEvent.click(screen.getByRole("button", { name: "📁 문서" }));
  expect(await screen.findByText("계약서.hwp")).toBeTruthy();
  expect(mock.browse).toHaveBeenLastCalledWith("d1", ["문서"]);
  expect(
    screen.getByRole("navigation", { name: "현재 위치" }).textContent,
  ).toBe("다운로드 › 문서");

  fireEvent.click(screen.getByRole("button", { name: "다운로드" }));
  expect(await screen.findByText("b-small.pdf")).toBeTruthy();
  expect(mock.browse).toHaveBeenLastCalledWith("d1", []);
});

test("파일을 열거나 탐색기에서 볼 때 디렉터리 기준 위치를 넘긴다", async () => {
  await open();
  fireEvent.click(screen.getByRole("button", { name: "📁 문서" }));
  await screen.findByText("계약서.hwp");

  fireEvent.click(screen.getByRole("button", { name: "계약서.hwp 열기" }));
  expect(mock.openEntry).toHaveBeenCalledWith("d1", ["문서", "계약서.hwp"]);

  fireEvent.click(
    screen.getByRole("button", { name: "계약서.hwp 탐색기에서 보기" }),
  );
  expect(mock.revealEntry).toHaveBeenCalledWith("d1", ["문서", "계약서.hwp"]);
});

test("읽을 수 없으면 사유를 보여주고 새로 고침으로 다시 읽는다", async () => {
  mock.browse.mockRejectedValueOnce({
    code: "directoryUnavailable",
    detail: "not found",
  });

  render(<DirectoryBrowserPage directory={directory()} onBack={onBack} />);
  expect((await screen.findByRole("alert")).textContent).toBe(
    "디렉터리를 읽을 수 없습니다. (not found)",
  );

  fireEvent.click(screen.getByRole("button", { name: "새로 고침" }));
  expect(await screen.findByText("b-small.pdf")).toBeTruthy();
});

test("빈 폴더를 알린다", async () => {
  mock.browse.mockResolvedValue({ location: [], entries: [] });
  render(<DirectoryBrowserPage directory={directory()} onBack={onBack} />);
  expect(await screen.findByText("이 폴더는 비어 있습니다.")).toBeTruthy();
});

test("항목이 많아도 보이는 범위만 그린다", async () => {
  const many = Array.from({ length: 10_000 }, (_, index) =>
    entry(`file-${String(index).padStart(5, "0")}.txt`),
  );
  mock.browse.mockResolvedValue({ location: [], entries: many });

  render(<DirectoryBrowserPage directory={directory()} onBack={onBack} />);
  await screen.findByText("file-00000.txt");

  expect(screen.getAllByRole("row").length).toBeLessThan(60);
  fireEvent.scroll(screen.getByRole("rowgroup"), {
    target: { scrollTop: 32 * 5000 },
  });
  await waitFor(() => expect(screen.getByText("file-05000.txt")).toBeTruthy());
  expect(screen.queryByText("file-00000.txt")).toBeNull();
});

test("← 디렉터리로 리스트에 돌아간다", async () => {
  await open();
  fireEvent.click(screen.getByRole("button", { name: "← 디렉터리" }));
  expect(onBack).toHaveBeenCalled();
});

test("영어에서는 내용 보기 화면에 한국어 문구가 없다", async () => {
  setLanguage("en");
  await open();

  expect(
    screen.getByRole("navigation", { name: "Current location" }),
  ).toBeTruthy();
  expect(screen.getByPlaceholderText("Filter by name")).toBeTruthy();
  expect(koreanLeft(await mockedData(mock), directory())).toEqual([]);
});
