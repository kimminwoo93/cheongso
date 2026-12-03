import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import * as api from "../api";
import type { FileEntry, Plan, Run, RunReport } from "../api";
import { CleanupFlow } from "./CleanupFlow";

vi.mock("../api", async (importOriginal) => ({
  isApiError: (await importOriginal<typeof api>()).isApiError,
  createPlan: vi.fn(),
  updatePlan: vi.fn(),
  discardPlan: vi.fn(),
  executePlan: vi.fn(),
  cancelJob: vi.fn(),
  undoRun: vi.fn(),
}));

const mock = vi.mocked(api);
const onClose = vi.fn();
const onShowHistory = vi.fn();

const file = (name: string): FileEntry => ({
  path: `/data/dl/${name}`,
  name,
  size: 1024,
  modifiedMs: new Date(2026, 10, 12).getTime(),
  createdMs: null,
});

function plan(change: Partial<Plan["directories"][number]> = {}): Plan {
  return {
    id: "plan1",
    createdMs: 0,
    directories: [
      {
        directoryId: "d1",
        alias: "다운로드",
        path: "/data/dl",
        skipped: null,
        included: true,
        dedupe: {
          removal: { kind: "trash" },
          groups: [
            {
              id: "g1",
              size: 1024,
              files: [file("a.pdf"), file("a (1).pdf"), file("sub/a.pdf")],
              keep: ["/data/dl/a.pdf"],
              included: true,
            },
          ],
        },
        ...change,
      },
    ],
  };
}

function run(change: Partial<Run> = {}): Run {
  return {
    id: "r1",
    startedMs: 0,
    finishedMs: 1,
    cancelled: false,
    directories: [
      {
        directoryId: "d1",
        alias: "다운로드",
        path: "/data/dl",
        summary: { done: 2, skipped: 0, failed: 0, reclaimedBytes: 2048 },
      },
    ],
    undoable: 0,
    trashed: 2,
    undoneMs: null,
    ...change,
  };
}

const show = () =>
  render(
    <CleanupFlow
      directoryIds={["d1"]}
      onClose={onClose}
      onShowHistory={onShowHistory}
    />,
  );

beforeEach(() => {
  mock.createPlan.mockResolvedValue(plan());
  mock.discardPlan.mockResolvedValue();
  mock.cancelJob.mockResolvedValue();
});

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

test("스캔 결과를 미리보기로 보여주고 실행 전에는 아무것도 바꾸지 않는다", async () => {
  show();

  expect(
    await screen.findByText("2개 파일을 휴지통으로 · 2.0KB 확보 예상"),
  ).toBeTruthy();
  expect(mock.createPlan).toHaveBeenCalledWith(["d1"], expect.any(Function));
  expect(screen.getByText("a.pdf 외 2개 · 각 1.0KB")).toBeTruthy();
  expect(screen.getByRole("button", { name: "2건 실행" })).toBeTruthy();
  expect(mock.executePlan).not.toHaveBeenCalled();
});

test("남길 파일이 하나뿐이면 그 파일은 해제할 수 없다", async () => {
  show();

  const kept = await screen.findByRole<HTMLInputElement>("checkbox", {
    name: "a.pdf 남기기",
  });
  expect(kept.checked).toBe(true);
  expect(kept.disabled).toBe(true);
  const other = screen.getByRole<HTMLInputElement>("checkbox", {
    name: "sub/a.pdf 남기기",
  });
  expect(other.checked).toBe(false);
  expect(other.disabled).toBe(false);
});

test("남길 파일을 추가하면 편집을 코어에 보내고 돌려받은 계획을 그린다", async () => {
  const edited = plan();
  edited.directories[0].dedupe!.groups[0].keep = [
    "/data/dl/a.pdf",
    "/data/dl/sub/a.pdf",
  ];
  mock.updatePlan.mockResolvedValue(edited);
  show();

  fireEvent.click(
    await screen.findByRole("checkbox", { name: "sub/a.pdf 남기기" }),
  );

  expect(mock.updatePlan).toHaveBeenCalledWith("plan1", {
    kind: "keep",
    directoryId: "d1",
    groupId: "g1",
    keep: ["/data/dl/a.pdf", "/data/dl/sub/a.pdf"],
  });
  expect(await screen.findByRole("button", { name: "1건 실행" })).toBeTruthy();
});

test("그룹을 제외하면 실행할 항목이 없어 실행 버튼이 비활성화된다", async () => {
  const edited = plan();
  edited.directories[0].dedupe!.groups[0].included = false;
  mock.updatePlan.mockResolvedValue(edited);
  show();

  fireEvent.click(
    await screen.findByRole("checkbox", { name: "a.pdf 그룹 정리" }),
  );

  expect(mock.updatePlan).toHaveBeenCalledWith("plan1", {
    kind: "group",
    directoryId: "d1",
    groupId: "g1",
    included: false,
  });
  const execute = await screen.findByRole<HTMLButtonElement>("button", {
    name: "0건 실행",
  });
  expect(execute.disabled).toBe(true);
});

test("중복이 없으면 없다고 알리고 실행 버튼을 보여주지 않는다", async () => {
  mock.createPlan.mockResolvedValue(
    plan({ dedupe: { removal: { kind: "trash" }, groups: [] } }),
  );
  show();

  expect(await screen.findByText("정리할 항목이 없습니다.")).toBeTruthy();
  expect(screen.queryByRole("button", { name: /건 실행/ })).toBeNull();
});

test("건너뛴 디렉터리는 사유를 보여준다", async () => {
  mock.createPlan.mockResolvedValue(
    plan({ skipped: "noTasks", included: false, dedupe: null }),
  );
  show();
  expect(
    await screen.findByText(
      "건너뜀: 이 프리셋에서 지금 실행할 수 있는 작업이 없음",
    ),
  ).toBeTruthy();
});

test("닫으면 계획을 버리고 돌아간다", async () => {
  show();
  fireEvent.click(await screen.findByRole("button", { name: "닫기" }));
  expect(mock.discardPlan).toHaveBeenCalledWith("plan1");
  expect(onClose).toHaveBeenCalled();
});

test("실행하면 결과와 문제 항목을 보여준다", async () => {
  const report: RunReport = {
    run: run({
      directories: [
        {
          directoryId: "d1",
          alias: "다운로드",
          path: "/data/dl",
          summary: { done: 1, skipped: 1, failed: 0, reclaimedBytes: 1024 },
        },
      ],
      trashed: 1,
    }),
    problems: [
      {
        seq: 2,
        directoryId: "d1",
        task: "dedupe",
        action: { kind: "trash", path: "/data/dl/sub/a.pdf" },
        result: { status: "skipped", reason: "changed" },
        bytes: 1024,
        undone: false,
      },
    ],
  };
  mock.executePlan.mockResolvedValue(report);
  show();

  fireEvent.click(await screen.findByRole("button", { name: "2건 실행" }));

  expect(await screen.findByText("정리 완료")).toBeTruthy();
  expect(mock.executePlan).toHaveBeenCalledWith("plan1", expect.any(Function));
  expect(
    screen.getByText("1건 정리 · 1건 건너뜀 · 0건 실패 · 1.0KB 확보"),
  ).toBeTruthy();
  expect(screen.getByText("스캔 이후 파일이 변경됨")).toBeTruthy();
  // 휴지통으로 보낸 실행은 앱에서 되돌릴 수 없으므로 되돌리기를 보여주지 않는다.
  expect(screen.queryByRole("button", { name: "되돌리기" })).toBeNull();
  expect(screen.getByText(/휴지통에서 직접 복원하세요/)).toBeTruthy();

  fireEvent.click(screen.getByRole("button", { name: "이력에서 보기" }));
  expect(onShowHistory).toHaveBeenCalledWith("r1");
});

test("보관 폴더로 옮긴 실행은 결과 화면에서 바로 되돌릴 수 있다", async () => {
  const archived = run({ undoable: 2, trashed: 0 });
  mock.executePlan.mockResolvedValue({ run: archived, problems: [] });
  mock.undoRun.mockResolvedValue({
    run: { ...archived, undoable: 0, undoneMs: 5 },
    restored: 2,
    problems: [],
  });
  show();
  fireEvent.click(await screen.findByRole("button", { name: "2건 실행" }));

  fireEvent.click(await screen.findByRole("button", { name: "되돌리기" }));

  expect(
    await screen.findByText("2건을 원래 위치로 되돌렸습니다."),
  ).toBeTruthy();
  expect(mock.undoRun).toHaveBeenCalledWith("r1", null, expect.any(Function));
  expect(screen.queryByRole("button", { name: "되돌리기" })).toBeNull();
});

test("스캔 중에는 진행 상황을 보여주고 취소하면 돌아간다", async () => {
  let fail: (reason: unknown) => void = () => {};
  mock.createPlan.mockImplementation((_ids, onProgress) => {
    onProgress({
      stage: "scan",
      directory: "다운로드",
      done: 1200,
      total: 0,
      bytesDone: 0,
      bytesTotal: 0,
      current: null,
    });
    return new Promise((_resolve, reject) => {
      fail = reject;
    });
  });
  show();

  expect(await screen.findByText("파일 1,200개 확인")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "취소" }));
  expect(mock.cancelJob).toHaveBeenCalled();
  expect(screen.getByRole("button", { name: "취소하는 중…" })).toBeTruthy();

  fail({ code: "cancelled" });
  await waitFor(() => expect(onClose).toHaveBeenCalled());
});

test("스캔이 실패하면 오류를 보여주고 닫을 수 있다", async () => {
  mock.createPlan.mockRejectedValue({ code: "busy" });
  show();

  expect((await screen.findByRole("alert")).textContent).toBe(
    "다른 정리 작업이 진행 중입니다.",
  );
  fireEvent.click(screen.getByRole("button", { name: "닫기" }));
  expect(onClose).toHaveBeenCalled();
});

test("실행을 시작하지 못하면 미리보기로 돌아와 계획을 버릴 수 있다", async () => {
  mock.executePlan.mockRejectedValue({ code: "busy" });
  show();
  fireEvent.click(await screen.findByRole("button", { name: "2건 실행" }));

  expect((await screen.findByRole("alert")).textContent).toBe(
    "다른 정리 작업이 진행 중입니다.",
  );
  fireEvent.click(screen.getByRole("button", { name: "닫기" }));
  expect(mock.discardPlan).toHaveBeenCalledWith("plan1");
});
