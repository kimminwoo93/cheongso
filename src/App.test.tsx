import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import * as api from "./api";
import type { Settings } from "./api";
import App from "./App";
import { setLanguage } from "./i18n";

vi.mock("./api", async (importOriginal) => ({
  isApiError: (await importOriginal<typeof api>()).isApiError,
  coreVersion: vi.fn(),
  appVersion: vi.fn(),
  getSettings: vi.fn(),
  saveSettings: vi.fn(),
  listDirectories: vi.fn(),
  suggestDirectories: vi.fn(),
  listPresets: vi.fn(),
  onPathsDropped: vi.fn(),
}));

const mock = vi.mocked(api);

const settings = (language: Settings["language"]): Settings => ({
  historyRetention: { days: 30, minRuns: 100 },
  quickRun: false,
  language,
});

beforeEach(() => {
  // 앱은 저장된 언어를 읽기 전에 기본 언어(영어)로 시작한다.
  setLanguage("en");
  mock.coreVersion.mockResolvedValue("0.1.0");
  mock.appVersion.mockResolvedValue("0.1.0");
  mock.saveSettings.mockImplementation((value) => Promise.resolve(value));
  mock.listDirectories.mockResolvedValue([]);
  mock.suggestDirectories.mockResolvedValue([]);
  mock.listPresets.mockResolvedValue([]);
  mock.onPathsDropped.mockReturnValue(() => {});
});

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

const sidebar = () =>
  screen.findByRole("navigation", { name: /Cheongso|청소/ });

test("저장된 언어가 영어면 영어로 켜진다", async () => {
  mock.getSettings.mockResolvedValue(settings("en"));
  render(<App />);

  const nav = await sidebar();
  expect(within(nav).getByRole("button", { name: "Settings" })).toBeTruthy();
  expect(
    await screen.findByRole("heading", { name: "Directories" }),
  ).toBeTruthy();
  expect(document.body.textContent).not.toMatch(/[가-힣]/);
});

test("저장된 언어를 알기 전에는 아무것도 그리지 않는다", async () => {
  let answer: (value: Settings) => void = () => {};
  mock.getSettings.mockReturnValue(
    new Promise((resolve) => {
      answer = resolve;
    }),
  );
  const { container } = render(<App />);
  expect(container.textContent).toBe("");

  answer(settings("ko"));

  const nav = await sidebar();
  expect(within(nav).getByRole("button", { name: "설정" })).toBeTruthy();
  expect(nav.textContent).not.toContain("Settings");
});

test("설정을 읽지 못하면 영어로 켜진다", async () => {
  mock.getSettings.mockRejectedValue({ code: "storage", detail: "broken" });
  render(<App />);

  const nav = await sidebar();
  expect(within(nav).getByRole("button", { name: "Directories" })).toBeTruthy();
});

test("설정에서 언어를 바꾸면 사이드바와 화면이 그 자리에서 바뀐다", async () => {
  mock.getSettings.mockResolvedValue(settings("en"));
  render(<App />);
  const nav = await sidebar();
  fireEvent.click(within(nav).getByRole("button", { name: "Settings" }));
  const select = await screen.findByRole<HTMLSelectElement>("combobox", {
    name: "Language",
  });
  await waitFor(() => expect(select.value).toBe("en"));

  fireEvent.change(select, { target: { value: "ko" } });

  expect(await within(nav).findByRole("button", { name: "설정" })).toBeTruthy();
  expect(screen.getByRole("heading", { name: "설정", level: 1 })).toBeTruthy();
  // 화면을 새로 만들지 않고 다시 그린다. 고른 값이 그대로 남아 있다.
  expect(
    screen.getByRole<HTMLSelectElement>("combobox", { name: "언어" }).value,
  ).toBe("ko");
  expect(screen.getByRole("status").textContent).toBe("설정을 저장했습니다.");
});
