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
import type {
  ClassifyMove,
  ClassifyPlan,
  FileEntry,
  Plan,
  Run,
  RunReport,
  VersionFile,
  VersionGroup,
} from "../api";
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
        versions: null,
        classify: null,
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
    task: "dedupe",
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
    task: "dedupe",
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

const version = (
  name: string,
  order: number,
  day: number,
  change: Partial<VersionFile> = {},
): VersionFile => ({
  path: `/data/dl/${name}`,
  name,
  size: 2048,
  modifiedMs: new Date(2026, 10, day, 14, 30).getTime(),
  createdMs: null,
  order,
  marker: `_v${order}`,
  archivedName: name.replace(".xlsx", `_202611${day}.xlsx`),
  strippedName: null,
  ...change,
});

function versionsPlan(change: Partial<VersionGroup> = {}): Plan {
  return plan({
    dedupe: null,
    versions: {
      removal: { kind: "archive", folder: "_이전 버전" },
      groups: [
        {
          id: "v1",
          baseName: "견적서",
          extension: "xlsx",
          files: [
            version("견적서_v1.xlsx", 1, 12),
            version("견적서_v2.xlsx", 2, 20),
            version("견적서_v3.xlsx", 3, 28),
          ],
          keep: ["/data/dl/견적서_v3.xlsx"],
          needsReview: false,
          included: true,
          ...change,
        },
      ],
    },
  });
}

test("버전 그룹은 최신본을 남기고 구버전의 보관 이름을 보여준다", async () => {
  mock.createPlan.mockResolvedValue(versionsPlan());
  show();

  expect(await screen.findByText("견적서 (.xlsx) · 3개 버전")).toBeTruthy();
  expect(screen.getByText("2개 파일을 보관 폴더(_이전 버전)로")).toBeTruthy();
  expect(screen.getByText("→ 견적서_v1_20261112.xlsx")).toBeTruthy();
  expect(screen.queryByText("→ 견적서_v3_20261128.xlsx")).toBeNull();
  expect(
    screen.getByText("순서 3 · 수정 2026-11-28 14:30 · 2.0KB"),
  ).toBeTruthy();
  const latest = screen.getByRole<HTMLInputElement>("checkbox", {
    name: "견적서_v3.xlsx 남기기",
  });
  expect(latest.checked && latest.disabled).toBe(true);
  expect(screen.getByRole("button", { name: "2건 실행" })).toBeTruthy();
});

test("버전 그룹의 편집은 파일 최신화 작업으로 보낸다", async () => {
  mock.createPlan.mockResolvedValue(versionsPlan());
  mock.updatePlan.mockResolvedValue(versionsPlan());
  show();

  fireEvent.click(
    await screen.findByRole("checkbox", { name: "견적서_v2.xlsx 남기기" }),
  );

  expect(mock.updatePlan).toHaveBeenCalledWith("plan1", {
    kind: "keep",
    directoryId: "d1",
    task: "versions",
    groupId: "v1",
    keep: ["/data/dl/견적서_v3.xlsx", "/data/dl/견적서_v2.xlsx"],
  });
});

test("확인이 필요한 그룹은 기본으로 빠져 있고 이유를 보여준다", async () => {
  mock.createPlan.mockResolvedValue(
    versionsPlan({
      files: [
        version("계약서_v1.xlsx", 1, 15),
        version("계약서_v2.xlsx", 2, 10),
      ],
      keep: ["/data/dl/계약서_v2.xlsx"],
      needsReview: true,
      included: false,
    }),
  );
  show();

  expect(
    await screen.findByText(
      "이름으로는 계약서_v2.xlsx이(가) 최신이지만 계약서_v1.xlsx이(가) 더 나중에 수정되었습니다.",
    ),
  ).toBeTruthy();
  expect(screen.getAllByText(/확인 필요/).length).toBe(2);
  const group = screen.getByRole<HTMLInputElement>("checkbox", {
    name: "견적서 (.xlsx) 그룹 정리",
  });
  expect(group.checked).toBe(false);
  const execute = screen.getByRole<HTMLButtonElement>("button", {
    name: "0건 실행",
  });
  expect(execute.disabled).toBe(true);
});

test("최신본의 이름을 바꿀 예정이면 알려준다", async () => {
  const files = [
    version("견적서_v1.xlsx", 1, 12),
    version("견적서_v2.xlsx", 2, 20, { strippedName: "견적서.xlsx" }),
  ];
  mock.createPlan.mockResolvedValue(
    versionsPlan({ files, keep: ["/data/dl/견적서_v2.xlsx"] }),
  );
  show();
  expect(
    await screen.findByText(
      "남긴 파일의 이름을 바꿉니다: 견적서_v2.xlsx → 견적서.xlsx",
    ),
  ).toBeTruthy();
});

test("중복 제거와 파일 최신화를 한 디렉터리에서 함께 보여준다", async () => {
  const both = plan();
  both.directories[0].versions = versionsPlan().directories[0].versions;
  mock.createPlan.mockResolvedValue(both);
  show();

  expect(
    await screen.findByRole("region", { name: "중복 파일 제거" }),
  ).toBeTruthy();
  expect(screen.getByRole("region", { name: "파일 최신화" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "4건 실행" })).toBeTruthy();
});

const move = (
  name: string,
  folder: string,
  change: Partial<ClassifyMove> = {},
): ClassifyMove => ({
  id: `m-${name}`,
  file: file(name),
  ruleId: "r1",
  folder,
  name,
  conflict: null,
  customFolder: false,
  included: true,
  ...change,
});

function classifyPlan(change: Partial<ClassifyPlan> = {}): Plan {
  return plan({
    dedupe: null,
    classify: {
      moves: [
        move("보고서.pdf", "문서"),
        move("a.pdf", "문서", { name: "a (2).pdf", conflict: "renamed" }),
        move("IMG_1.jpg", "이미지/2026"),
      ],
      newFolders: ["이미지", "이미지/2026"],
      unmatchedCount: 9,
      recentCount: 0,
      duplicates: { kind: "trash" },
      ...change,
    },
  });
}

test("분류 계획은 대상 폴더별로 묶어 보여준다", async () => {
  mock.createPlan.mockResolvedValue(classifyPlan());
  show();

  expect(
    await screen.findByText(
      "3개 파일 이동 · 폴더 2개 새로 만듦 · 규칙에 맞지 않아 남는 파일 9개",
    ),
  ).toBeTruthy();
  expect(screen.getByText("문서/ (2)")).toBeTruthy();
  const images = screen.getByText("이미지/2026/ (1)");
  expect(within(images).getByText("새 폴더")).toBeTruthy();
  expect(
    screen.getByText("→ a (2).pdf · 같은 이름이 있어 이름 변경"),
  ).toBeTruthy();
  expect(screen.getByRole("button", { name: "3건 실행" })).toBeTruthy();
});

test("분류 항목을 제외하는 편집을 보낸다", async () => {
  mock.createPlan.mockResolvedValue(classifyPlan());
  const edited = classifyPlan();
  edited.directories[0].classify!.moves[0].included = false;
  mock.updatePlan.mockResolvedValue(edited);
  show();

  fireEvent.click(
    await screen.findByRole("checkbox", { name: "보고서.pdf 옮기기" }),
  );

  expect(mock.updatePlan).toHaveBeenCalledWith("plan1", {
    kind: "move",
    directoryId: "d1",
    moveId: "m-보고서.pdf",
    included: false,
  });
  expect(await screen.findByRole("button", { name: "2건 실행" })).toBeTruthy();
});

test("분류 항목의 대상 폴더를 바꾼다", async () => {
  mock.createPlan.mockResolvedValue(classifyPlan());
  mock.updatePlan.mockResolvedValue(classifyPlan());
  show();

  fireEvent.click(
    await screen.findByRole("button", {
      name: "IMG_1.jpg 대상 폴더 변경",
    }),
  );
  const input = screen.getByRole<HTMLInputElement>("textbox", {
    name: "IMG_1.jpg 대상 폴더",
  });
  expect(input.value).toBe("이미지/2026");
  fireEvent.change(input, { target: { value: "여행/제주" } });
  fireEvent.click(screen.getByRole("button", { name: "확인" }));

  expect(mock.updatePlan).toHaveBeenCalledWith("plan1", {
    kind: "target",
    directoryId: "d1",
    moveId: "m-IMG_1.jpg",
    folder: "여행/제주",
  });
});

test("건너뛰는 충돌과 중복은 사유를 보여주고 건너뛴 항목은 고를 수 없다", async () => {
  mock.createPlan.mockResolvedValue(
    classifyPlan({
      moves: [
        move("a.pdf", "문서", { conflict: "skipped" }),
        move("b.pdf", "문서", { conflict: "duplicate" }),
        move("c.pdf", "기타", { conflict: "blocked" }),
      ],
      newFolders: [],
      unmatchedCount: 0,
    }),
  );
  show();

  expect(await screen.findByText("같은 이름이 있어 옮기지 않음")).toBeTruthy();
  expect(
    screen.getByText("같은 내용의 파일이 이미 있어 휴지통으로"),
  ).toBeTruthy();
  const skipped = screen.getByRole<HTMLInputElement>("checkbox", {
    name: "a.pdf 옮기기",
  });
  expect(skipped.checked || !skipped.disabled).toBe(false);
  expect(
    screen.getByText("대상 폴더 이름의 파일이나 링크가 있어 옮길 수 없음"),
  ).toBeTruthy();
  expect(screen.getByText("기타/ (0)")).toBeTruthy();
  expect(screen.getByText("1개 파일 이동")).toBeTruthy();
  expect(screen.getByRole("button", { name: "1건 실행" })).toBeTruthy();
});

test("옮길 파일이 없으면 없다고 알린다", async () => {
  mock.createPlan.mockResolvedValue(
    classifyPlan({ moves: [], newFolders: [], unmatchedCount: 0 }),
  );
  show();
  expect(await screen.findByText("옮길 파일이 없습니다.")).toBeTruthy();
  expect(screen.queryByRole("button", { name: /건 실행/ })).toBeNull();
});
