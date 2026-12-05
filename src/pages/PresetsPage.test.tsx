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
import type { Plan } from "../api";
import { setLanguage } from "../i18n";
import {
  builtInPreset,
  defaults,
  directory,
  koreanLeft,
  mockedData,
  userPreset,
} from "../testing";
import { PresetsPage } from "./PresetsPage";

vi.mock("../api", async (importOriginal) => ({
  isApiError: (await importOriginal<typeof api>()).isApiError,
  previewPreset: vi.fn(),
  cancelJob: vi.fn(),
  discardPlan: vi.fn(),
  executePlan: vi.fn(),
  updatePlan: vi.fn(),
  listPresets: vi.fn(),
  listDirectories: vi.fn(),
  presetDefaults: vi.fn(),
  savePreset: vi.fn(),
  duplicatePreset: vi.fn(),
  deletePreset: vi.fn(),
  exportPreset: vi.fn(),
  importPreset: vi.fn(),
}));

const mock = vi.mocked(api);

beforeEach(() => {
  mock.listPresets.mockResolvedValue([builtInPreset, userPreset]);
  mock.listDirectories.mockResolvedValue([directory({ presetId: "p1" })]);
  mock.presetDefaults.mockResolvedValue(defaults);
  mock.savePreset.mockImplementation(async (preset) => preset);
  mock.deletePreset.mockResolvedValue(["d1"]);
});

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

const nameInput = () =>
  screen.findByRole<HTMLInputElement>("textbox", { name: "이름" });
const button = (name: string) =>
  screen.getByRole<HTMLButtonElement>("button", { name });

async function openUserPreset() {
  render(<PresetsPage />);
  fireEvent.click(await screen.findByRole("button", { name: "내 프리셋" }));
  expect((await nameInput()).value).toBe("내 프리셋");
}

test("기본 제공 프리셋은 수정할 수 없고 복제만 할 수 있다", async () => {
  mock.duplicatePreset.mockResolvedValue({ ...userPreset, id: "p2" });

  render(<PresetsPage />);

  expect((await nameInput()).closest("fieldset")!.disabled).toBe(true);
  expect(screen.queryByRole("button", { name: "저장" })).toBeNull();
  expect(screen.queryByRole("button", { name: "삭제" })).toBeNull();

  fireEvent.click(button("복제"));
  await waitFor(() =>
    expect(mock.duplicatePreset).toHaveBeenCalledWith(
      "builtin:downloads",
      "다운로드 정리 (복사본)",
    ),
  );
});

test("변경이 없으면 저장할 수 없고, 고치면 바뀐 프리셋을 저장한다", async () => {
  await openUserPreset();
  expect(button("저장").disabled).toBe(true);

  fireEvent.change(await nameInput(), { target: { value: "바꾼 이름" } });
  fireEvent.click(screen.getByRole("checkbox", { name: "② 파일 최신화" }));
  expect(screen.getByLabelText("저장하지 않은 변경이 있습니다")).toBeTruthy();
  fireEvent.click(button("저장"));

  await waitFor(() =>
    expect(mock.savePreset).toHaveBeenCalledWith({
      ...userPreset,
      name: "바꾼 이름",
      versions: defaults.versions,
    }),
  );
});

test("저장이 거부되면 어느 항목이 왜 잘못됐는지 알린다", async () => {
  mock.savePreset.mockRejectedValue({
    code: "invalidPreset",
    field: "classify.rules[0].target",
    reason: "escapesDirectory",
  });
  await openUserPreset();

  fireEvent.click(screen.getByRole("checkbox", { name: "③ 파일 자동 분류" }));
  fireEvent.click(button("+ 규칙 추가"));
  fireEvent.change(screen.getByRole("textbox", { name: "규칙 1 대상 폴더" }), {
    target: { value: "../밖" },
  });
  fireEvent.click(button("저장"));

  expect((await screen.findByRole("alert")).textContent).toBe(
    "③ 파일 자동 분류 › 규칙 1번 › 대상 폴더: 대상 디렉터리를 벗어나는 경로(. 또는 ..)는 쓸 수 없습니다.",
  );
  expect(mock.savePreset.mock.calls[0][0].classify?.rules[0]).toEqual({
    id: "",
    conditions: [{ kind: "category", name: "문서" }],
    target: "../밖",
  });
});

test("이름 조건을 정규식으로 저장하고, 고르면 쓰는 법을 알려준다", async () => {
  await openUserPreset();
  fireEvent.click(screen.getByRole("checkbox", { name: "③ 파일 자동 분류" }));
  fireEvent.click(button("+ 규칙 추가"));
  fireEvent.change(
    screen.getByRole("combobox", { name: "규칙 1 조건 1 종류" }),
    {
      target: { value: "name" },
    },
  );
  expect(screen.queryByText(/이름 전체에 맞추려면/)).toBeNull();

  fireEvent.change(screen.getByRole("combobox", { name: "이름 일치 방식" }), {
    target: { value: "regex" },
  });
  // 정규식은 앞뒤 공백도 그대로 보낸다.
  fireEvent.change(
    screen.getAllByRole("textbox", { name: "이름" }).slice(-1)[0],
    {
      target: { value: "^IMG_\\d{4} $" },
    },
  );
  expect(screen.getByText(/이름 전체에 맞추려면/)).toBeTruthy();
  fireEvent.click(button("저장"));

  await waitFor(() => expect(mock.savePreset).toHaveBeenCalled());
  expect(
    mock.savePreset.mock.calls[0][0].classify!.rules[0].conditions,
  ).toEqual([{ kind: "name", match: "regex", text: "^IMG_\\d{4} $" }]);
});

test("일치 방식을 정규식으로 바꾸면 쓰던 글자가 같은 뜻으로 남는다", async () => {
  await openUserPreset();
  fireEvent.click(screen.getByRole("checkbox", { name: "③ 파일 자동 분류" }));
  fireEvent.click(button("+ 규칙 추가"));
  fireEvent.change(
    screen.getByRole("combobox", { name: "규칙 1 조건 1 종류" }),
    { target: { value: "name" } },
  );
  const text = () =>
    screen
      .getAllByRole<HTMLInputElement>("textbox", { name: "이름" })
      .slice(-1)[0];
  const mode = () => screen.getByRole("combobox", { name: "이름 일치 방식" });

  fireEvent.change(mode(), { target: { value: "startsWith" } });
  fireEvent.change(text(), { target: { value: "보고서 (1).v2" } });
  fireEvent.change(mode(), { target: { value: "regex" } });

  // 괄호와 마침표가 문법으로 읽히지 않게 하고, "시작"이던 뜻을 ^ 로 옮긴다.
  expect(text().value).toBe("^보고서 \\(1\\)\\.v2");
  expect(text().maxLength).toBe(200);
  expect(text().getAttribute("aria-describedby")).toBe(
    screen.getByText(/이름 전체에 맞추려면/).id,
  );

  // 정규식에서 다른 방식으로 돌아갈 때는 건드리지 않는다.
  fireEvent.change(mode(), { target: { value: "contains" } });
  expect(text().value).toBe("^보고서 \\(1\\)\\.v2");
});

test("버전 표기로 볼 정규식을 한 줄에 하나씩 적어 저장한다", async () => {
  await openUserPreset();
  fireEvent.click(screen.getByRole("checkbox", { name: "② 파일 최신화" }));
  const patterns = screen.getByRole<HTMLTextAreaElement>("textbox", {
    name: "사용자 정의 패턴 (정규식, 한 줄에 하나)",
  });
  expect(patterns.getAttribute("aria-describedby")).toBe(
    screen.getByText(/이름의 끝에 맞으면/).id,
  );

  // 쉼표와 앞뒤 공백도 정규식의 일부다.
  fireEvent.change(patterns, { target: { value: "_r(\\d{1,3})\n draft" } });
  fireEvent.click(button("저장"));

  await waitFor(() => expect(mock.savePreset).toHaveBeenCalled());
  expect(mock.savePreset.mock.calls[0][0].versions!.markers.custom).toEqual([
    "_r(\\d{1,3})",
    " draft",
  ]);
});

test("날짜 변수의 기준을 촬영 일시로 저장한다", async () => {
  await openUserPreset();
  fireEvent.click(screen.getByRole("checkbox", { name: "③ 파일 자동 분류" }));
  fireEvent.change(screen.getByRole("combobox", { name: "날짜 변수 기준" }), {
    target: { value: "captured" },
  });
  fireEvent.click(button("저장"));

  await waitFor(() => expect(mock.savePreset).toHaveBeenCalled());
  expect(mock.savePreset.mock.calls[0][0].classify!.dateSource).toBe(
    "captured",
  );
});

test("규칙의 대상 폴더에 변수를 넣고 순서를 바꾼다", async () => {
  await openUserPreset();
  fireEvent.click(screen.getByRole("checkbox", { name: "③ 파일 자동 분류" }));
  fireEvent.click(button("+ 규칙 추가"));
  fireEvent.change(screen.getByRole("textbox", { name: "규칙 1 대상 폴더" }), {
    target: { value: "사진/" },
  });
  fireEvent.click(button("{연도}"));
  fireEvent.click(button("+ 규칙 추가"));
  fireEvent.click(button("규칙 2 위로"));
  fireEvent.click(button("저장"));

  await waitFor(() => expect(mock.savePreset).toHaveBeenCalled());
  const rules = mock.savePreset.mock.calls[0][0].classify!.rules;
  expect(rules.map((rule) => rule.target)).toEqual(["", "사진/{연도}"]);
});

test("저장하지 않은 변경이 있으면 다른 프리셋으로 가기 전에 확인한다", async () => {
  await openUserPreset();
  fireEvent.change(await nameInput(), { target: { value: "바꾼 이름" } });

  fireEvent.click(button("다운로드 정리기본"));
  const dialog = screen.getByRole("dialog");
  fireEvent.click(within(dialog).getByRole("button", { name: "취소" }));
  expect((await nameInput()).value).toBe("바꾼 이름");

  fireEvent.click(button("다운로드 정리기본"));
  fireEvent.click(
    within(screen.getByRole("dialog")).getByRole("button", { name: "버리기" }),
  );
  expect((await nameInput()).value).toBe("다운로드 정리");
  expect(mock.savePreset).not.toHaveBeenCalled();
});

test("삭제 전에 연결된 디렉터리를 알리고 확인을 받는다", async () => {
  await openUserPreset();
  expect(screen.getByText("사용 중: 다운로드")).toBeTruthy();

  fireEvent.click(button("삭제"));
  const dialog = screen.getByRole("dialog");
  expect(within(dialog).getByText("다운로드")).toBeTruthy();
  expect(mock.deletePreset).not.toHaveBeenCalled();

  fireEvent.click(within(dialog).getByRole("button", { name: "삭제" }));
  await waitFor(() => expect(mock.deletePreset).toHaveBeenCalledWith("p1"));
});

test("모든 작업을 끄면 아무 작업도 하지 않는다고 경고한다", async () => {
  await openUserPreset();
  fireEvent.click(screen.getByRole("checkbox", { name: "① 중복 파일 제거" }));
  expect(
    screen.getByText("이 프리셋은 아무 작업도 하지 않습니다."),
  ).toBeTruthy();
});

test("새 프리셋은 저장 전까지 저장되지 않은 상태다", async () => {
  render(<PresetsPage />);
  await nameInput();
  fireEvent.click(button("+ 새 프리셋"));

  expect((await nameInput()).value).toBe("새 프리셋");
  expect(button("저장").disabled).toBe(false);
  fireEvent.click(button("저장"));
  await waitFor(() =>
    expect(mock.savePreset).toHaveBeenCalledWith(
      expect.objectContaining({ id: "", name: "새 프리셋" }),
    ),
  );
});

const previewPlan: Plan = {
  id: "preview1",
  createdMs: 0,
  overlaps: [],
  cross: null,
  directories: [
    {
      directoryId: "d1",
      alias: "다운로드",
      path: "/data/dl",
      skipped: null,
      included: true,
      preset: { id: "p1", name: "바꾼 이름", temporary: false },
      excludedTasks: [],
      dedupe: {
        removal: { kind: "trash" },
        groups: [
          {
            id: "g1",
            size: 1024,
            included: true,
            keep: ["/data/dl/a.pdf"],
            files: ["a.pdf", "a (1).pdf"].map((name) => ({
              path: `/data/dl/${name}`,
              name,
              size: 1024,
              modifiedMs: 0,
              createdMs: null,
            })),
          },
        ],
      },
      versions: null,
      classify: {
        moves: [
          {
            id: "m1",
            file: {
              path: "/data/dl/보고서.pdf",
              name: "보고서.pdf",
              size: 1024,
              modifiedMs: 0,
              createdMs: null,
            },
            ruleId: null,
            folder: "문서",
            name: "보고서.pdf",
            conflict: null,
            customFolder: false,
            included: true,
          },
        ],
        newFolders: ["문서"],
        unmatchedCount: 0,
        recentCount: 0,
        duplicates: null,
      },
    },
  ],
};

test("저장하지 않은 설정으로 살펴본 결과는 고치거나 실행할 수 없다", async () => {
  mock.previewPreset.mockResolvedValue(previewPlan);
  const onPreviewChange = vi.fn();
  render(<PresetsPage onPreviewChange={onPreviewChange} />);
  fireEvent.click(await screen.findByRole("button", { name: "내 프리셋" }));
  fireEvent.change(await nameInput(), { target: { value: "바꾼 이름" } });

  fireEvent.click(button("이 설정으로 살펴보기"));

  expect(mock.previewPreset).toHaveBeenCalledWith(
    "d1",
    { ...userPreset, name: "바꾼 이름" },
    expect.any(Function),
  );
  expect(await screen.findByText(/고치거나 실행할 수 없고/)).toBeTruthy();
  expect(onPreviewChange).toHaveBeenLastCalledWith(true);
  expect(screen.queryByRole("button", { name: /건 실행/ })).toBeNull();
  for (const box of screen.getAllByRole<HTMLInputElement>("checkbox"))
    expect(box.disabled).toBe(true);
  expect(screen.queryByRole("combobox")).toBeNull();
  expect(screen.getByText("보고서.pdf")).toBeTruthy();
  expect(screen.queryByRole("button", { name: /대상 폴더 변경/ })).toBeNull();
  // 파일을 확인하는 것은 된다.
  expect(screen.getByRole("button", { name: "보고서.pdf 열기" })).toBeTruthy();

  // 닫으면 고치던 내용 그대로 편집 화면으로 돌아온다.
  fireEvent.click(button("닫기"));

  expect((await nameInput()).value).toBe("바꾼 이름");
  expect(screen.getByLabelText("저장하지 않은 변경이 있습니다")).toBeTruthy();
  expect(onPreviewChange).toHaveBeenLastCalledWith(false);
  expect(mock.savePreset).not.toHaveBeenCalled();
  expect(mock.discardPlan).not.toHaveBeenCalled();
  expect(mock.executePlan).not.toHaveBeenCalled();
});

test("설정이 잘못됐으면 살펴보지 못한 이유를 알리고 돌아올 수 있다", async () => {
  mock.previewPreset.mockRejectedValue({
    code: "invalidPreset",
    field: "name",
    reason: "empty",
  });
  await openUserPreset();

  fireEvent.click(button("이 설정으로 살펴보기"));

  // 고칠 수 있는 편집 화면으로 바로 돌아와 이유를 보여준다.
  expect((await screen.findByRole("alert")).textContent).toContain("이름");
  expect((await nameInput()).value).toBe("내 프리셋");
  expect(button("이 설정으로 살펴보기")).toBeTruthy();
});

test("고른 디렉터리로 살펴보고, 읽을 수 없는 디렉터리는 고를 수 없다", async () => {
  mock.listDirectories.mockResolvedValue([
    directory({ id: "d0", alias: "외장", status: "missing" }),
    directory({ id: "d1", alias: "다운로드" }),
    directory({ id: "d2", alias: "문서" }),
  ]);
  mock.previewPreset.mockResolvedValue(previewPlan);
  await openUserPreset();
  const select = screen.getByRole<HTMLSelectElement>("combobox", {
    name: "미리보기에 쓸 디렉터리",
  });

  expect(within(select).queryByText("외장")).toBeNull();
  expect(select.value).toBe("d1");
  fireEvent.change(select, { target: { value: "d2" } });
  fireEvent.click(button("이 설정으로 살펴보기"));

  expect(mock.previewPreset).toHaveBeenCalledWith(
    "d2",
    userPreset,
    expect.any(Function),
  );
});

test("읽을 수 있는 디렉터리가 없으면 살펴볼 수 없다고 알린다", async () => {
  mock.listDirectories.mockResolvedValue([directory({ status: "missing" })]);
  await openUserPreset();

  expect(
    screen.getByText(/미리보기에 쓸 수 있는 디렉터리가 없습니다/),
  ).toBeTruthy();
  expect(
    screen.queryByRole("button", { name: "이 설정으로 살펴보기" }),
  ).toBeNull();
});

test("살펴보는 도중 취소하면 고치던 내용 그대로 돌아온다", async () => {
  mock.previewPreset.mockRejectedValue({ code: "cancelled" });
  await openUserPreset();
  fireEvent.change(await nameInput(), { target: { value: "바꾼 이름" } });

  fireEvent.click(button("이 설정으로 살펴보기"));

  expect((await nameInput()).value).toBe("바꾼 이름");
  expect(screen.queryByRole("alert")).toBeNull();
});

test("기본 제공 프리셋도 살펴볼 수 있고, 작업이 없으면 살펴볼 수 없다", async () => {
  mock.previewPreset.mockResolvedValue(previewPlan);
  render(<PresetsPage />);
  await nameInput();

  fireEvent.click(button("이 설정으로 살펴보기"));
  expect(mock.previewPreset).toHaveBeenCalledWith(
    "d1",
    builtInPreset,
    expect.any(Function),
  );
  fireEvent.click(await screen.findByRole("button", { name: "닫기" }));

  fireEvent.click(await screen.findByRole("button", { name: "내 프리셋" }));
  fireEvent.click(
    await screen.findByRole("checkbox", { name: "① 중복 파일 제거" }),
  );
  expect(button("이 설정으로 살펴보기").disabled).toBe(true);
});

test("영어에서는 프리셋 편집 화면에 한국어 문구가 없다", async () => {
  setLanguage("en");
  render(<PresetsPage />);
  fireEvent.click(await screen.findByRole("button", { name: "내 프리셋" }));
  await screen.findByRole("textbox", { name: "Name" });

  // 세 작업을 모두 켜고 규칙을 하나 더해 편집 화면을 다 펼친다.
  for (const title of [/Keep latest version/, /Sort into folders/])
    fireEvent.click(screen.getByRole("checkbox", { name: title }));
  fireEvent.click(screen.getByRole("button", { name: "+ Add rule" }));

  expect(screen.getByRole("button", { name: "Save" })).toBeTruthy();
  expect(screen.getByLabelText("Rule 1: Target folder")).toBeTruthy();
  // 알아보는 표기의 예로 일부러 둔 한글 하나만 남는다. (PRD-0008, 2026-12-06 결정)
  expect(koreanLeft(await mockedData(mock))).toEqual(["복사본"]);
});
