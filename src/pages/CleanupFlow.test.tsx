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
import { koreanLeft, mockedData } from "../testing";
import type {
  ClassifyMove,
  ClassifyPlan,
  FileEntry,
  Plan,
  Preset,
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
  findCrossDuplicates: vi.fn(),
  historyEntries: vi.fn(),
  saveReport: vi.fn(),
  openFile: vi.fn(),
  listPresets: vi.fn(),
  swapPlanPreset: vi.fn(),
  revealFile: vi.fn(),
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
        preset: { id: "p1", name: "다운로드 정리", temporary: false },
        excludedTasks: [],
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
    overlaps: [],
    cross: null,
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
        tasks: [],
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
  mock.listPresets.mockResolvedValue([]);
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

/** 치울 파일을 보관 폴더로 보내는 계획. 빠른 실행이 멈추지 않고 실행한다. */
function archivingPlan(): Plan {
  const base = plan();
  base.directories[0].dedupe!.removal = { kind: "archive", folder: "_중복" };
  return base;
}

const showQuick = () =>
  render(
    <CleanupFlow
      directoryIds={["d1"]}
      quick
      onClose={onClose}
      onShowHistory={onShowHistory}
    />,
  );

test("빠른 실행은 미리보기 없이 살펴본 계획을 그대로 실행한다", async () => {
  mock.createPlan.mockResolvedValue(archivingPlan());
  mock.executePlan.mockResolvedValue({
    run: run(),
    problems: [],
    skipped: [],
  });

  showQuick();

  expect(await screen.findByText("정리 완료")).toBeTruthy();
  expect(mock.executePlan).toHaveBeenCalledWith("plan1", expect.any(Function));
  expect(mock.updatePlan).not.toHaveBeenCalled();
  expect(screen.queryByRole("status")).toBeNull();
});

test("빠른 실행은 살펴보기가 끝날 때 누른 취소도 지킨다", async () => {
  let finish: (value: Plan) => void = () => {};
  mock.createPlan.mockImplementation(
    () =>
      new Promise((resolve) => {
        finish = resolve;
      }),
  );
  mock.cancelJob.mockResolvedValue();
  mock.discardPlan.mockResolvedValue();
  showQuick();

  fireEvent.click(await screen.findByRole("button", { name: "취소" }));
  // 취소가 코어에 닿기 전에 살펴보기가 끝났다.
  finish(plan());

  await waitFor(() => expect(onClose).toHaveBeenCalled());
  expect(mock.executePlan).not.toHaveBeenCalled();
  expect(mock.discardPlan).toHaveBeenCalledWith("plan1");
});

test("빠른 실행을 시작하지 못하면 미리보기에서 다시 정할 수 있다", async () => {
  mock.createPlan.mockResolvedValue(archivingPlan());
  mock.executePlan.mockRejectedValue({ code: "busy" });

  showQuick();

  expect(await screen.findByRole("alert")).toBeTruthy();
  expect(screen.getByRole("button", { name: /건 실행/ })).toBeTruthy();
  expect(screen.queryByRole("status")).toBeNull();
});

test("빠른 실행도 정리할 것이 없으면 실행하지 않는다", async () => {
  mock.createPlan.mockResolvedValue(
    plan({ dedupe: { removal: { kind: "trash" }, groups: [] } }),
  );

  showQuick();

  expect(await screen.findByText("정리할 항목이 없습니다.")).toBeTruthy();
  expect(mock.executePlan).not.toHaveBeenCalled();
});

test("빠른 실행은 디렉터리가 겹치면 미리보기에서 멈춘다", async () => {
  mock.createPlan.mockResolvedValue({
    ...archivingPlan(),
    overlaps: [{ outer: "d1", inner: "d2" }],
  });

  showQuick();

  const note = (await screen.findByRole("status")).textContent;
  expect(note).toContain("빠른 실행을 멈췄습니다");
  expect(note).toContain("서로 겹칩니다");
  expect(note).not.toContain("휴지통");
  expect(mock.executePlan).not.toHaveBeenCalled();
  expect(screen.getByRole("button", { name: /실행/ })).toBeTruthy();
});

test("빠른 실행은 휴지통으로 보낼 파일이 있으면 미리보기에서 멈춘다", async () => {
  // 기본 계획은 중복 2개를 휴지통으로 보낸다.
  showQuick();

  const note = (await screen.findByRole("status")).textContent;
  expect(note).toContain("빠른 실행을 멈췄습니다");
  expect(note).toContain("휴지통으로 보낼 파일이 2개");
  expect(mock.executePlan).not.toHaveBeenCalled();
  expect(screen.getByRole("button", { name: "2건 실행" })).toBeTruthy();
});

test("빠른 실행은 끈 작업의 휴지통 항목은 세지 않는다", async () => {
  const trashOff = plan({ excludedTasks: ["dedupe"] });
  const versions = versionsPlan().directories[0].versions;
  trashOff.directories[0].versions = versions;
  mock.createPlan.mockResolvedValue(trashOff);
  mock.executePlan.mockResolvedValue({
    run: run(),
    problems: [],
    skipped: [],
  });

  showQuick();

  expect(await screen.findByText("정리 완료")).toBeTruthy();
  expect(mock.executePlan).toHaveBeenCalledTimes(1);
});

test("빠른 실행은 변경이 100건을 넘으면 미리보기에서 멈춘다", async () => {
  const many = (count: number) => {
    const big = archivingPlan();
    const group = big.directories[0].dedupe!.groups[0];
    group.files = [
      file("a.pdf"),
      ...Array.from({ length: count }, (_, i) => file(`a (${i + 1}).pdf`)),
    ];
    return big;
  };
  mock.executePlan.mockResolvedValue({
    run: run(),
    problems: [],
    skipped: [],
  });

  // 딱 100건은 실행한다.
  mock.createPlan.mockResolvedValue(many(100));
  const first = showQuick();
  expect(await screen.findByText("정리 완료")).toBeTruthy();
  expect(mock.executePlan).toHaveBeenCalledTimes(1);
  first.unmount();

  mock.createPlan.mockResolvedValue(many(101));
  showQuick();
  const note = (await screen.findByRole("status")).textContent;
  expect(note).toContain("변경이 101건으로 100건을 넘습니다");
  expect(mock.executePlan).toHaveBeenCalledTimes(1);
});

test("빠른 실행은 확인이 필요한 항목을 남기고 그 수를 알린다", async () => {
  const needsReview = versionsPlan();
  const groups = needsReview.directories[0].versions!.groups;
  needsReview.directories[0].versions!.groups = [
    groups[0],
    { ...groups[0], id: "v-review", needsReview: true, included: false },
  ];
  mock.createPlan.mockResolvedValue(needsReview);
  mock.executePlan.mockResolvedValue({
    run: run(),
    problems: [],
    skipped: [],
  });

  showQuick();

  expect((await screen.findByRole("status")).textContent).toContain(
    "확인이 필요한 1건",
  );
  expect(mock.executePlan).toHaveBeenCalledTimes(1);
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
          tasks: [],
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
    skipped: [],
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
  mock.executePlan.mockResolvedValue({
    run: archived,
    problems: [],
    skipped: [],
  });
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
      task: null,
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

/** 파일 하나를 문서 폴더로 옮기는 분류 계획. */
const oneMove = () =>
  classifyPlan({ moves: [move("보고서.pdf", "문서")], newFolders: [] })
    .directories[0].classify;

/** 디렉터리 셋: 중복이 있는 다운로드, 정리할 것이 없는 작업 폴더, 읽을 수 없는 외장 백업. */
function batchPlan(): Plan {
  const [downloads] = plan({
    classify: oneMove(),
  }).directories;
  return {
    id: "plan1",
    createdMs: 0,
    directories: [
      downloads,
      {
        ...downloads,
        directoryId: "d2",
        alias: "작업 폴더",
        path: "/data/work",
        dedupe: null,
        classify: null,
        versions: {
          removal: { kind: "archive", folder: "_이전 버전" },
          groups: versionsPlan({ needsReview: true, included: false })
            .directories[0].versions!.groups,
        },
      },
      {
        ...downloads,
        directoryId: "d3",
        alias: "외장 백업",
        path: "/Volumes/Backup",
        skipped: "unavailable",
        included: false,
        dedupe: null,
        classify: null,
      },
    ],
    overlaps: [],
    cross: null,
  };
}

const showBatch = () =>
  render(
    <CleanupFlow
      directoryIds={["d1", "d2", "d3"]}
      onClose={onClose}
      onShowHistory={onShowHistory}
    />,
  );

test("여러 디렉터리는 디렉터리별·작업별 요약과 합계를 보여준다", async () => {
  mock.createPlan.mockResolvedValue(batchPlan());
  showBatch();

  const downloads = await screen.findByRole("region", { name: "다운로드" });
  expect(mock.createPlan).toHaveBeenCalledWith(
    ["d1", "d2", "d3"],
    expect.any(Function),
  );
  expect(
    within(downloads).getByText(
      "중복 파일 제거 2 · 자동 분류 1 · 2.0KB 확보 예상",
    ),
  ).toBeTruthy();
  const work = screen.getByRole("region", { name: "작업 폴더" });
  expect(within(work).getByText("정리할 항목 없음")).toBeTruthy();
  expect(within(work).getByText("확인 필요 1")).toBeTruthy();
  const backup = screen.getByRole("region", { name: "외장 백업" });
  expect(
    within(backup).getByText("건너뜀: 디렉터리를 읽을 수 없음"),
  ).toBeTruthy();
  expect(within(backup).queryByRole("checkbox")).toBeNull();
  expect(screen.getByText("3건 · 2.0KB 확보 예상")).toBeTruthy();
  expect(screen.getByRole("button", { name: "3건 실행" })).toBeTruthy();
});

test("여러 디렉터리의 상세는 접혀 있다가 펼치면 항목을 고칠 수 있다", async () => {
  mock.createPlan.mockResolvedValue(batchPlan());
  mock.updatePlan.mockResolvedValue(batchPlan());
  showBatch();

  const work = await screen.findByRole("region", { name: "작업 폴더" });
  expect(
    within(work).queryByRole("checkbox", { name: /그룹 정리/ }),
  ).toBeNull();

  fireEvent.click(screen.getByRole("button", { name: "작업 폴더 상세 보기" }));
  fireEvent.click(within(work).getByRole("checkbox", { name: /그룹 정리/ }));

  expect(mock.updatePlan).toHaveBeenCalledWith(
    "plan1",
    expect.objectContaining({
      kind: "group",
      directoryId: "d2",
      task: "versions",
      included: true,
    }),
  );
});

test("디렉터리를 제외하면 그 변경은 합계에서 빠진다", async () => {
  const excluded = batchPlan();
  excluded.directories[0].included = false;
  mock.createPlan.mockResolvedValue(batchPlan());
  mock.updatePlan.mockResolvedValue(excluded);
  showBatch();

  fireEvent.click(
    await screen.findByRole("checkbox", { name: "다운로드 포함" }),
  );

  expect(mock.updatePlan).toHaveBeenCalledWith("plan1", {
    kind: "directory",
    directoryId: "d1",
    included: false,
  });
  const downloads = await screen.findByRole("region", { name: "다운로드" });
  expect(await within(downloads).findByText("이번 실행에서 제외")).toBeTruthy();
  const execute = screen.getByRole<HTMLButtonElement>("button", {
    name: "0건 실행",
  });
  expect(execute.disabled).toBe(true);
});

test("작업을 끄면 편집을 보내고 그 작업의 변경은 세지 않는다", async () => {
  const off = plan({
    excludedTasks: ["dedupe"],
    classify: oneMove(),
  });
  mock.createPlan.mockResolvedValue(plan({ classify: oneMove() }));
  mock.updatePlan.mockResolvedValue(off);
  show();

  fireEvent.click(
    await screen.findByRole("checkbox", { name: "중복 파일 제거 실행" }),
  );

  expect(mock.updatePlan).toHaveBeenCalledWith("plan1", {
    kind: "task",
    directoryId: "d1",
    task: "dedupe",
    included: false,
  });
  expect(await screen.findByText("이번 실행에서 끔")).toBeTruthy();
  expect(screen.queryByRole("checkbox", { name: /그룹 정리/ })).toBeNull();
  expect(screen.getByRole("button", { name: "1건 실행" })).toBeTruthy();
});

test("포함 관계인 디렉터리를 함께 고르면 경고한다", async () => {
  mock.createPlan.mockResolvedValue({
    ...batchPlan(),
    overlaps: [{ outer: "d1", inner: "d2" }],
  });
  showBatch();

  expect((await screen.findByRole("alert")).textContent).toContain(
    "다운로드 안에 작업 폴더이(가) 있습니다.",
  );
});

function batchReport(): RunReport {
  const summary = { done: 3, skipped: 0, failed: 1, reclaimedBytes: 2048 };
  return {
    run: run({
      startedMs: 0,
      finishedMs: 12_000,
      directories: [
        {
          directoryId: "d1",
          alias: "다운로드",
          path: "/data/dl",
          summary,
          tasks: [
            {
              task: "dedupe",
              summary: { ...summary, done: 2 },
            },
            {
              task: "classify",
              summary: { done: 1, skipped: 0, failed: 0, reclaimedBytes: 0 },
            },
          ],
        },
        {
          directoryId: "d2",
          alias: "작업 폴더",
          path: "/data/work",
          summary: { done: 0, skipped: 0, failed: 0, reclaimedBytes: 0 },
          tasks: [],
        },
      ],
    }),
    problems: [
      {
        seq: 4,
        directoryId: "d1",
        task: "dedupe",
        action: { kind: "trash", path: "/data/dl/sub/잠금.pdf" },
        result: { status: "failed", detail: "file is in use" },
        bytes: 1024,
        undone: false,
      },
    ],
    skipped: [{ directoryId: "d3", alias: "외장 백업", reason: "unavailable" }],
  };
}

test("결과는 디렉터리별·작업별 건수와 건너뛴 디렉터리, 소요 시간을 보여준다", async () => {
  mock.createPlan.mockResolvedValue(batchPlan());
  mock.executePlan.mockResolvedValue(batchReport());
  showBatch();
  fireEvent.click(await screen.findByRole("button", { name: "3건 실행" }));

  expect(await screen.findByText("소요 시간 12초")).toBeTruthy();
  const downloads = screen.getByRole("listitem", { name: "다운로드" });
  expect(
    within(downloads).getByText("3건 정리 · 실패 1 · 2.0KB 확보"),
  ).toBeTruthy();
  expect(
    within(downloads).getByText("중복 파일 제거 2 · 자동 분류 1"),
  ).toBeTruthy();
  expect(within(downloads).getByText("sub/잠금.pdf")).toBeTruthy();
  expect(within(downloads).getByText("file is in use")).toBeTruthy();
  const backup = screen.getByRole("listitem", { name: "외장 백업" });
  expect(
    within(backup).getByText("건너뜀: 디렉터리를 읽을 수 없음"),
  ).toBeTruthy();
});

test("리포트를 텍스트와 CSV로 내보낸다", async () => {
  const report = batchReport();
  mock.createPlan.mockResolvedValue(batchPlan());
  mock.executePlan.mockResolvedValue(report);
  mock.saveReport.mockResolvedValue(true);
  mock.historyEntries.mockResolvedValue(report.problems);
  showBatch();
  fireEvent.click(await screen.findByRole("button", { name: "3건 실행" }));

  fireEvent.click(
    await screen.findByRole("button", { name: "리포트 내보내기" }),
  );
  expect(await screen.findByText("리포트를 저장했습니다.")).toBeTruthy();
  const [textName, text] = mock.saveReport.mock.calls[0];
  expect(textName).toMatch(/^청소-리포트-\d{8}-\d{4}\.txt$/);
  expect(text).toContain("외장 백업 — 건너뜀: 디렉터리를 읽을 수 없음");

  fireEvent.click(screen.getByRole("button", { name: "CSV로 내보내기" }));
  await waitFor(() => expect(mock.saveReport).toHaveBeenCalledTimes(2));
  expect(mock.historyEntries).toHaveBeenCalledWith("r1");
  const [csvName, csv] = mock.saveReport.mock.calls[1];
  expect(csvName).toMatch(/\.csv$/);
  expect(csv).toContain("다운로드,중복 파일 제거,휴지통,실패,file is in use");
});

test("저장을 취소하면 저장했다고 알리지 않는다", async () => {
  mock.executePlan.mockResolvedValue({ ...batchReport(), skipped: [] });
  mock.saveReport.mockResolvedValue(false);
  show();
  fireEvent.click(await screen.findByRole("button", { name: "2건 실행" }));

  fireEvent.click(
    await screen.findByRole("button", { name: "리포트 내보내기" }),
  );

  await waitFor(() => expect(mock.saveReport).toHaveBeenCalled());
  expect(screen.queryByText("리포트를 저장했습니다.")).toBeNull();
});

test("실행 중에는 처리 중인 디렉터리와 작업을 보여준다", async () => {
  mock.executePlan.mockImplementation((_id, onProgress) => {
    onProgress({
      stage: "execute",
      directory: "작업 폴더",
      task: "versions",
      done: 87,
      total: 151,
      bytesDone: 0,
      bytesTotal: 0,
      current: "견적서_v2.xlsx",
    });
    return new Promise(() => {});
  });
  show();
  fireEvent.click(await screen.findByRole("button", { name: "2건 실행" }));

  expect(
    await screen.findByText("작업 폴더 › 파일 최신화 › 견적서_v2.xlsx"),
  ).toBeTruthy();
  expect(screen.getByText("87 / 151")).toBeTruthy();
});

test("편집을 반영하는 동안에는 실행하거나 다시 고칠 수 없다", async () => {
  let finish: (plan: Plan) => void = () => {};
  mock.updatePlan.mockReturnValue(
    new Promise((resolve) => {
      finish = resolve;
    }),
  );
  show();
  const group = await screen.findByRole<HTMLInputElement>("checkbox", {
    name: /그룹 정리/,
  });

  fireEvent.click(group);

  const execute = screen.getByRole<HTMLButtonElement>("button", {
    name: "2건 실행",
  });
  await waitFor(() => expect(execute.disabled).toBe(true));
  expect(group.matches(":disabled")).toBe(true);

  finish(plan());
  await waitFor(() => expect(execute.disabled).toBe(false));
  expect(mock.updatePlan).toHaveBeenCalledTimes(1);
});

test("이름을 바꿀 최신본과 분류가 치울 중복도 건수와 확보 용량에 넣는다", async () => {
  const [versions] = versionsPlan({
    files: [
      version("견적서_v1.xlsx", 1, 12),
      version("견적서_v2.xlsx", 2, 20, { strippedName: "견적서.xlsx" }),
    ],
    keep: ["/data/dl/견적서_v2.xlsx"],
  }).directories;
  mock.createPlan.mockResolvedValue(
    plan({
      dedupe: null,
      versions: versions.versions,
      classify: classifyPlan({
        moves: [move("a.pdf", "문서", { conflict: "duplicate" })],
        newFolders: [],
      }).directories[0].classify,
    }),
  );
  show();

  // 구버전 보관 1 + 이름 변경 1 + 분류 중복 1(휴지통, 1KB).
  expect(await screen.findByText("3건 · 1.0KB 확보 예상")).toBeTruthy();
});

test("포함 관계 경고는 한쪽을 제외하면 사라진다", async () => {
  const overlapping = batchPlan();
  overlapping.overlaps = [{ outer: "d1", inner: "d2" }];
  overlapping.directories[1].included = false;
  mock.createPlan.mockResolvedValue(overlapping);
  showBatch();

  await screen.findByRole("region", { name: "다운로드" });
  expect(screen.queryByRole("alert")).toBeNull();
});

/** 중복 제거를 하는 디렉터리 둘. 작업 폴더는 보관 폴더로 옮긴다. */
function twoDedupes(): Plan {
  const [downloads] = plan().directories;
  return {
    id: "plan1",
    createdMs: 0,
    directories: [
      downloads,
      {
        ...downloads,
        directoryId: "d2",
        alias: "작업 폴더",
        path: "/data/work",
        dedupe: { removal: { kind: "archive", folder: "_중복" }, groups: [] },
      },
    ],
    overlaps: [],
    cross: null,
  };
}

function withCross(): Plan {
  return {
    ...twoDedupes(),
    cross: {
      groups: [
        {
          id: "x1",
          size: 2048,
          files: [
            { ...file("사진.jpg"), directoryId: "d1" },
            {
              ...file("사본.jpg"),
              path: "/data/work/sub/사본.jpg",
              size: 2048,
              directoryId: "d2",
            },
          ],
          keep: ["/data/dl/사진.jpg"],
          included: true,
        },
      ],
    },
  };
}

const showTwo = () =>
  render(
    <CleanupFlow
      directoryIds={["d1", "d2"]}
      onClose={onClose}
      onShowHistory={onShowHistory}
    />,
  );

test("중복 제거를 하는 디렉터리가 둘 이상이면 디렉터리 사이의 중복을 찾을 수 있다", async () => {
  mock.createPlan.mockResolvedValue(twoDedupes());
  mock.findCrossDuplicates.mockResolvedValue(withCross());
  showTwo();

  fireEvent.click(
    await screen.findByRole("button", { name: "디렉터리 사이의 중복 찾기" }),
  );

  const cross = await screen.findByRole("region", {
    name: "디렉터리 사이의 중복",
  });
  expect(mock.findCrossDuplicates).toHaveBeenCalledWith(
    "plan1",
    expect.any(Function),
  );
  // 어느 디렉터리의 파일인지 보이고, 치우는 파일은 그 디렉터리의 방식을 따른다.
  expect(within(cross).getByText("다운로드/사진.jpg")).toBeTruthy();
  expect(within(cross).getByText("작업 폴더/sub/사본.jpg")).toBeTruthy();
  expect(within(cross).getByText("보관")).toBeTruthy();
  // 다운로드의 2건에 디렉터리 사이의 1건을 더한다. 보관은 확보 용량에 넣지 않는다.
  expect(screen.getByText("3건 · 2.0KB 확보 예상")).toBeTruthy();
  expect(screen.queryByRole("button", { name: /중복 찾기/ })).toBeNull();
});

test("디렉터리 사이의 중복 그룹을 제외하거나 남길 파일을 바꾼다", async () => {
  mock.createPlan.mockResolvedValue(withCross());
  mock.updatePlan.mockResolvedValue(withCross());
  showTwo();
  const cross = await screen.findByRole("region", {
    name: "디렉터리 사이의 중복",
  });

  fireEvent.click(
    within(cross).getByRole("checkbox", { name: "사진.jpg 그룹 정리" }),
  );
  expect(mock.updatePlan).toHaveBeenCalledWith("plan1", {
    kind: "crossGroup",
    groupId: "x1",
    included: false,
  });

  await waitFor(() =>
    expect(
      within(cross)
        .getByRole("checkbox", { name: "작업 폴더/sub/사본.jpg 남기기" })
        .matches(":disabled"),
    ).toBe(false),
  );
  fireEvent.click(
    within(cross).getByRole("checkbox", {
      name: "작업 폴더/sub/사본.jpg 남기기",
    }),
  );
  expect(mock.updatePlan).toHaveBeenLastCalledWith("plan1", {
    kind: "crossKeep",
    groupId: "x1",
    keep: ["/data/dl/사진.jpg", "/data/work/sub/사본.jpg"],
  });
});

test("디렉터리 사이의 중복 찾기를 취소하면 미리보기로 돌아온다", async () => {
  mock.createPlan.mockResolvedValue(twoDedupes());
  mock.findCrossDuplicates.mockRejectedValue({ code: "cancelled" });
  showTwo();

  fireEvent.click(
    await screen.findByRole("button", { name: "디렉터리 사이의 중복 찾기" }),
  );

  expect(
    await screen.findByRole("button", { name: "디렉터리 사이의 중복 찾기" }),
  ).toBeTruthy();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(onClose).not.toHaveBeenCalled();
});

test("중복 제거를 하는 디렉터리가 하나뿐이면 디렉터리 사이의 중복을 묻지 않는다", async () => {
  const one = twoDedupes();
  one.directories[1].excludedTasks = ["dedupe"];
  mock.createPlan.mockResolvedValue(one);
  showTwo();

  await screen.findByRole("region", { name: "다운로드" });
  expect(
    screen.queryByRole("region", { name: "디렉터리 사이의 중복" }),
  ).toBeNull();
});

test("미리보기에서 파일을 열거나 위치를 볼 수 있다", async () => {
  mock.openFile.mockResolvedValue();
  mock.revealFile.mockResolvedValue();
  show();

  fireEvent.click(
    await screen.findByRole("button", { name: "sub/a.pdf 열기" }),
  );
  fireEvent.click(screen.getByRole("button", { name: "a.pdf 위치 보기" }));

  expect(mock.openFile).toHaveBeenCalledWith("/data/dl/sub/a.pdf");
  expect(mock.revealFile).toHaveBeenCalledWith("/data/dl/a.pdf");
  expect(mock.updatePlan).not.toHaveBeenCalled();
});

test("파일을 열지 못하면 알리고 미리보기는 그대로 둔다", async () => {
  mock.openFile.mockRejectedValue({ code: "outsideDirectory" });
  show();

  fireEvent.click(await screen.findByRole("button", { name: "a.pdf 열기" }));

  expect((await screen.findByRole("alert")).textContent).toBe(
    "등록한 디렉터리 밖의 경로는 볼 수 없습니다.",
  );
  expect(screen.getByRole("button", { name: "2건 실행" })).toBeTruthy();
});

test("사라진 파일을 열려고 하면 파일 문제로 알리고, 다시 열면 지운다", async () => {
  mock.openFile.mockRejectedValueOnce({
    code: "directoryUnavailable",
    detail: "No such file",
  });
  mock.openFile.mockResolvedValue();
  show();

  fireEvent.click(await screen.findByRole("button", { name: "a.pdf 열기" }));
  expect((await screen.findByRole("alert")).textContent).toBe(
    "파일을 열 수 없습니다. (No such file)",
  );

  fireEvent.click(screen.getByRole("button", { name: "a.pdf 열기" }));
  await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
});

test("실행을 시작한 뒤에 도착한 열기 오류는 진행 화면을 가리지 않는다", async () => {
  let fail: (reason: unknown) => void = () => {};
  mock.openFile.mockReturnValue(
    new Promise<void>((_, reject) => {
      fail = reject;
    }),
  );
  mock.executePlan.mockReturnValue(new Promise(() => {}));
  show();

  fireEvent.click(await screen.findByRole("button", { name: "a.pdf 열기" }));
  fireEvent.click(screen.getByRole("button", { name: "2건 실행" }));
  await waitFor(() => expect(mock.executePlan).toHaveBeenCalled());
  fail({ code: "outsideDirectory" });
  await Promise.resolve();

  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.getByRole("button", { name: "취소" })).toBeTruthy();
});

const presetOf = (id: string, name: string): Preset => ({
  id,
  name,
  description: "",
  builtIn: false,
  dedupe: null,
  versions: null,
  classify: null,
});

test("이번 실행에 쓸 프리셋을 바꾸면 그 디렉터리를 다시 살펴본다", async () => {
  mock.listPresets.mockResolvedValue([
    presetOf("p1", "다운로드 정리"),
    presetOf("p2", "버전만"),
  ]);
  const swapped = plan({
    preset: { id: "p2", name: "버전만", temporary: true },
    dedupe: null,
  });
  mock.swapPlanPreset.mockResolvedValue(swapped);
  show();

  const select = await screen.findByRole<HTMLSelectElement>("combobox", {
    name: "다운로드: 이번 실행에 쓸 프리셋",
  });
  await waitFor(() => expect(select.disabled).toBe(false));
  expect(select.value).toBe("p1");
  expect(screen.queryByText("이번 실행만")).toBeNull();

  // 고르기만 해서는 다시 살펴보지 않는다.
  fireEvent.change(select, { target: { value: "p2" } });
  expect(mock.swapPlanPreset).not.toHaveBeenCalled();
  expect(screen.getByText(/꺼 둔 작업은 사라지고/)).toBeTruthy();
  fireEvent.click(
    screen.getByRole("button", { name: "이 프리셋으로 다시 살펴보기" }),
  );

  expect(mock.swapPlanPreset).toHaveBeenCalledWith(
    "plan1",
    "d1",
    "p2",
    expect.any(Function),
  );
  expect(await screen.findByText("이번 실행만")).toBeTruthy();
  expect(
    screen.getByRole<HTMLSelectElement>("combobox", {
      name: "다운로드: 이번 실행에 쓸 프리셋",
    }).value,
  ).toBe("p2");
});

test("프리셋을 바꾸지 못하면 알리고 원래 미리보기로 돌아온다", async () => {
  mock.listPresets.mockResolvedValue([
    presetOf("p1", "다운로드 정리"),
    presetOf("p2", "버전만"),
  ]);
  mock.swapPlanPreset.mockRejectedValue({ code: "presetNotFound" });
  show();
  const select = await screen.findByRole<HTMLSelectElement>("combobox");
  await waitFor(() => expect(select.disabled).toBe(false));

  fireEvent.change(select, { target: { value: "p2" } });
  fireEvent.click(
    screen.getByRole("button", { name: "이 프리셋으로 다시 살펴보기" }),
  );

  expect((await screen.findByRole("alert")).textContent).toBe(
    "프리셋을 찾을 수 없습니다.",
  );
  expect(screen.getByRole<HTMLSelectElement>("combobox").value).toBe("p1");
  expect(screen.getByRole("button", { name: "2건 실행" })).toBeTruthy();
});

test("프리셋 목록을 읽지 못하면 쓰는 프리셋만 보여주고 바꿀 수 없다", async () => {
  mock.listPresets.mockRejectedValue({ code: "storage", detail: "presets" });
  show();

  const select = await screen.findByRole<HTMLSelectElement>("combobox");

  expect(select.disabled).toBe(true);
  expect(within(select).getByText("다운로드 정리")).toBeTruthy();
});

test("읽을 수 없어 건너뛴 디렉터리에서는 프리셋을 바꾸지 않는다", async () => {
  mock.createPlan.mockResolvedValue(
    plan({ skipped: "unavailable", included: false, dedupe: null }),
  );
  show();

  await screen.findByText("건너뜀: 디렉터리를 읽을 수 없음");

  expect(screen.queryByRole("combobox")).toBeNull();
});

const expectQuickStopsForTrash = async (count: number) => {
  showQuick();
  const note = (await screen.findByRole("status")).textContent;
  expect(note).toContain(`휴지통으로 보낼 파일이 ${count}개`);
  expect(mock.executePlan).not.toHaveBeenCalled();
};

test("빠른 실행은 구버전을 휴지통으로 보내는 계획에서도 멈춘다", async () => {
  const trashing = versionsPlan();
  trashing.directories[0].versions!.removal = { kind: "trash" };
  mock.createPlan.mockResolvedValue(trashing);

  const removed = trashing.directories[0].versions!.groups.reduce(
    (sum, group) => sum + group.files.length - group.keep.length,
    0,
  );
  await expectQuickStopsForTrash(removed);
});

test("빠른 실행은 분류하다 같은 내용을 휴지통으로 보내는 계획에서도 멈춘다", async () => {
  mock.createPlan.mockResolvedValue(
    classifyPlan({
      moves: [
        move("보고서.pdf", "문서"),
        move("a.pdf", "문서", { conflict: "duplicate" }),
      ],
      duplicates: { kind: "trash" },
    }),
  );

  await expectQuickStopsForTrash(1);
});

test("빠른 실행은 디렉터리 사이의 중복을 휴지통으로 보내는 계획에서도 멈춘다", async () => {
  const crossing = withCross();
  // 디렉터리 안의 중복은 없고, 휴지통을 쓰는 d1의 파일이 디렉터리 사이 중복으로 치워진다.
  crossing.directories[0].dedupe!.groups = [];
  crossing.cross!.groups[0].keep = ["/data/work/sub/사본.jpg"];
  mock.createPlan.mockResolvedValue(crossing);

  await expectQuickStopsForTrash(1);
});

test("빠른 실행을 멈춘 안내는 계획을 고치면 사라진다", async () => {
  const edited = plan();
  edited.directories[0].dedupe!.groups[0].included = false;
  mock.updatePlan.mockResolvedValue(edited);
  showQuick();
  expect(await screen.findByRole("status")).toBeTruthy();

  fireEvent.click(screen.getByRole("checkbox", { name: /a\.pdf 그룹/ }));

  await waitFor(() => expect(screen.queryByRole("status")).toBeNull());
  expect(mock.executePlan).not.toHaveBeenCalled();
});

test("영어에서는 미리보기와 결과 화면에 한국어 문구가 없다", async () => {
  setLanguage("en");
  const full = plan();
  full.directories[0].versions = versionsPlan().directories[0].versions;
  full.directories[0].classify = classifyPlan().directories[0].classify;
  mock.createPlan.mockResolvedValue(full);
  mock.executePlan.mockResolvedValue({
    run: run(),
    problems: [],
    skipped: [],
  });
  show();

  const execute = await screen.findByRole("button", {
    name: /^Run \d+ changes$/,
  });
  expect(screen.getByText("Remove duplicates")).toBeTruthy();
  expect(screen.getByText("Keep latest version")).toBeTruthy();
  expect(screen.getByText("Sort into folders")).toBeTruthy();
  expect(koreanLeft(await mockedData(mock))).toEqual([]);

  fireEvent.click(execute);

  expect(await screen.findByText("Cleanup finished")).toBeTruthy();
  expect(koreanLeft(await mockedData(mock))).toEqual([]);
});
