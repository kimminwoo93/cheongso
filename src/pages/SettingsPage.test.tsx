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
import type { Settings } from "../api";
import { getLanguage } from "../i18n";
import { SettingsPage } from "./SettingsPage";

vi.mock("../api", () => ({
  appVersion: vi.fn(),
  getSettings: vi.fn(),
  saveSettings: vi.fn(),
  clearHistory: vi.fn(),
  clearHashCache: vi.fn(),
  revealData: vi.fn(),
}));

const mock = vi.mocked(api);

const settings = (days: number, minRuns: number): Settings => ({
  historyRetention: { days, minRuns },
  quickRun: false,
  language: "ko",
});

const show = () => render(<SettingsPage coreVersion="0.1.0" />);

const daysInput = () =>
  screen.findByRole<HTMLInputElement>("spinbutton", { name: /보존 기간/ });

beforeEach(() => {
  mock.appVersion.mockResolvedValue("0.2.0");
  mock.getSettings.mockResolvedValue(settings(30, 100));
  mock.saveSettings.mockImplementation((value) => Promise.resolve(value));
});

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

test("빠른 실행은 꺼져 있고, 켜면 다른 설정은 그대로 두고 저장한다", async () => {
  mock.getSettings.mockResolvedValue(settings(90, 5));
  mock.saveSettings.mockImplementation(async (value) => value);
  show();
  const toggle = await screen.findByRole<HTMLInputElement>("checkbox", {
    name: "빠른 실행 사용",
  });
  await waitFor(() => expect(toggle.disabled).toBe(false));
  expect(toggle.checked).toBe(false);

  fireEvent.click(toggle);

  await waitFor(() =>
    expect(mock.saveSettings).toHaveBeenCalledWith({
      historyRetention: { days: 90, minRuns: 5 },
      quickRun: true,
      language: "ko",
    }),
  );
  await waitFor(() => expect(toggle.checked).toBe(true));
});

test("저장 응답이 오기 전에 다른 항목을 저장해도 앞서 고친 값이 남는다", async () => {
  mock.getSettings.mockResolvedValue(settings(30, 100));
  const pending: ((value: unknown) => void)[] = [];
  mock.saveSettings.mockImplementation(
    (value) =>
      new Promise((resolve) => {
        pending.push(() => resolve(value));
      }),
  );
  show();
  const toggle = await screen.findByRole<HTMLInputElement>("checkbox", {
    name: "빠른 실행 사용",
  });
  await waitFor(() => expect(toggle.disabled).toBe(false));
  const days = screen.getByRole("spinbutton", { name: /보존 기간/ });

  fireEvent.change(days, { target: { value: "365" } });
  fireEvent.blur(days);
  fireEvent.click(toggle);

  expect(mock.saveSettings).toHaveBeenLastCalledWith({
    historyRetention: { days: 365, minRuns: 100 },
    quickRun: true,
    language: "ko",
  });
  pending.forEach((resolve) => resolve(undefined));
  await waitFor(() => expect(toggle.checked).toBe(true));
});

test("저장된 보존 기간과 버전을 보여준다", async () => {
  show();

  expect((await daysInput()).value).toBe("30");
  expect(
    screen.getByRole<HTMLInputElement>("spinbutton", { name: /최소/ }).value,
  ).toBe("100");
  expect(await screen.findByText("청소 0.2.0 · 코어 0.1.0")).toBeTruthy();
});

test("입력을 마치면 저장하고, 입력하는 도중의 값은 저장하지 않는다", async () => {
  show();
  const input = await daysInput();

  fireEvent.change(input, { target: { value: "3" } });
  fireEvent.change(input, { target: { value: "365" } });
  expect(mock.saveSettings).not.toHaveBeenCalled();

  fireEvent.blur(input);

  expect(mock.saveSettings).toHaveBeenCalledTimes(1);
  expect(mock.saveSettings).toHaveBeenCalledWith(settings(365, 100));
  expect((await screen.findByRole("status")).textContent).toBe(
    "설정을 저장했습니다.",
  );
});

test("값이 그대로면 다시 저장하지 않는다", async () => {
  show();

  fireEvent.blur(await daysInput());

  expect(mock.saveSettings).not.toHaveBeenCalled();
});

test("범위를 벗어난 값은 저장하지 않고 저장된 값을 알려준다", async () => {
  show();
  const input = await daysInput();

  for (const bad of ["0", "", "3651", "1.5"]) {
    fireEvent.change(input, { target: { value: bad } });
    fireEvent.blur(input);
  }

  expect(mock.saveSettings).not.toHaveBeenCalled();
  expect(input.getAttribute("aria-invalid")).toBe("true");
  expect(screen.getByText(/지금 저장된 값은 30일, 100건입니다/)).toBeTruthy();
});

test("설정을 읽지 못하면 오류를 보여주고 고칠 수 없게 한다", async () => {
  mock.getSettings.mockRejectedValue({ code: "storage", detail: "settings" });
  show();

  expect((await screen.findByRole("alert")).textContent).toContain(
    "앱 데이터를 읽거나 쓸 수 없습니다.",
  );
  expect(
    screen.getByRole<HTMLInputElement>("spinbutton", { name: /보존 기간/ })
      .disabled,
  ).toBe(true);

  // 다른 동작을 해도 읽지 못했다는 안내는 남는다.
  mock.clearHashCache.mockResolvedValue();
  fireEvent.click(screen.getByRole("button", { name: "해시 캐시 지우기" }));
  await screen.findByText("해시 캐시를 지웠습니다.");
  expect(screen.getByRole("alert").textContent).toContain(
    "실행 이력을 자동으로 지우지 않습니다.",
  );
});

test("Enter로도 저장하고 최소 건수도 함께 보낸다", async () => {
  show();
  await daysInput();
  const runs = screen.getByRole("spinbutton", { name: /최소/ });

  fireEvent.change(runs, { target: { value: "0" } });
  fireEvent.keyDown(runs, { key: "Enter" });

  expect(mock.saveSettings).toHaveBeenCalledWith(settings(30, 0));
});

test("입력란을 떠나지 않고 화면을 나가도 고친 값을 저장한다", async () => {
  const { unmount } = show();
  fireEvent.change(await daysInput(), { target: { value: "365" } });

  unmount();

  expect(mock.saveSettings).toHaveBeenCalledWith(settings(365, 100));
});

test("올바르지 않은 값은 화면을 나가도 저장하지 않는다", async () => {
  const { unmount } = show();
  const input = await daysInput();
  for (const bad of ["-5", "1e2"]) {
    fireEvent.change(input, { target: { value: bad } });
  }

  unmount();

  expect(mock.saveSettings).not.toHaveBeenCalled();
});

test("이력은 확인을 받은 뒤에만 지운다", async () => {
  mock.clearHistory.mockResolvedValue(12);
  show();
  await daysInput();

  fireEvent.click(screen.getByRole("button", { name: "이력 모두 지우기" }));
  const dialog = screen.getByRole("dialog");
  expect(dialog.textContent).toContain("지난 실행을 되돌릴 수 없습니다");
  fireEvent.click(within(dialog).getByRole("button", { name: "취소" }));
  expect(mock.clearHistory).not.toHaveBeenCalled();

  fireEvent.click(screen.getByRole("button", { name: "이력 모두 지우기" }));
  fireEvent.click(
    within(screen.getByRole("dialog")).getByRole("button", {
      name: "모두 지우기",
    }),
  );

  expect((await screen.findByRole("status")).textContent).toBe(
    "실행 이력 12건을 지웠습니다.",
  );
});

test("정리 작업 중이라 지우지 못하면 알린다", async () => {
  mock.clearHashCache.mockRejectedValue({ code: "busy" });
  show();
  await daysInput();

  fireEvent.click(screen.getByRole("button", { name: "해시 캐시 지우기" }));

  expect((await screen.findByRole("alert")).textContent).toBe(
    "다른 정리 작업이 진행 중입니다.",
  );
});

test("해시 캐시를 지우고 데이터 폴더를 연다", async () => {
  mock.clearHashCache.mockResolvedValue();
  mock.revealData.mockResolvedValue();
  show();
  await daysInput();

  fireEvent.click(screen.getByRole("button", { name: "해시 캐시 지우기" }));
  expect((await screen.findByRole("status")).textContent).toBe(
    "해시 캐시를 지웠습니다.",
  );

  fireEvent.click(screen.getByRole("button", { name: "데이터 폴더 열기" }));
  await waitFor(() => expect(mock.revealData).toHaveBeenCalled());
  await waitFor(() => expect(screen.queryByRole("status")).toBeNull());
});

test("언어를 고르면 저장하고 그 자리에서 화면이 바뀐다", async () => {
  show();
  const select = await screen.findByRole<HTMLSelectElement>("combobox", {
    name: "언어",
  });
  await waitFor(() => expect(select.value).toBe("ko"));
  // 선택지는 각 언어의 이름 그대로다. 지금 언어를 못 읽어도 고를 수 있다.
  expect(within(select).getByRole("option", { name: "English" })).toBeTruthy();
  expect(within(select).getByRole("option", { name: "한국어" })).toBeTruthy();

  fireEvent.change(select, { target: { value: "en" } });

  await waitFor(() =>
    expect(mock.saveSettings).toHaveBeenCalledWith({
      historyRetention: { days: 30, minRuns: 100 },
      quickRun: false,
      language: "en",
    }),
  );
  await waitFor(() => expect(getLanguage()).toBe("en"));
  expect(document.documentElement.lang).toBe("en");
});

test("언어를 저장하지 못하면 화면의 언어를 바꾸지 않는다", async () => {
  mock.saveSettings.mockRejectedValue({ code: "storage", detail: "disk full" });
  show();
  const select = await screen.findByRole<HTMLSelectElement>("combobox", {
    name: "언어",
  });
  await waitFor(() => expect(select.value).toBe("ko"));

  fireEvent.change(select, { target: { value: "en" } });

  expect((await screen.findByRole("alert")).textContent).toContain("disk full");
  expect(getLanguage()).toBe("ko");
  expect(select.value).toBe("ko");
});
