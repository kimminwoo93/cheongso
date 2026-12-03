import { invoke } from "@tauri-apps/api/core";
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import App from "./App";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

afterEach(() => {
  cleanup();
  vi.mocked(invoke).mockReset();
});

test("코어 커맨드가 돌려준 버전을 표시한다", async () => {
  vi.mocked(invoke).mockResolvedValue("9.9.9");

  render(<App />);

  expect(await screen.findByText("코어 버전 9.9.9")).toBeTruthy();
  expect(invoke).toHaveBeenCalledWith("core_version");
});

test("코어 호출이 실패하면 오류를 표시한다", async () => {
  vi.mocked(invoke).mockRejectedValue("boom");

  render(<App />);

  expect((await screen.findByRole("alert")).textContent).toBe(
    "코어 호출 실패: boom",
  );
});
