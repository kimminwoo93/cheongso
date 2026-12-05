// 정리 흐름: 살펴보기 → 미리보기 → 실행 → 결과.
// docs/wireframes/SCR-03-plan-preview.md, SCR-04-run-progress-report.md

import {
  createContext,
  useContext,
  useEffect,
  useId,
  useRef,
  useState,
} from "react";
import * as api from "../api";
import type {
  ClassifyMove,
  ClassifyPlan,
  CrossGroup,
  DirectoryPlan,
  DuplicateGroup,
  JournalEntry,
  Plan,
  PlanEdit,
  Preset,
  Progress,
  Removal,
  RunReport,
  Task,
  UndoReport,
  VersionGroup,
} from "../api";
import { isApiError } from "../api";
import {
  compareNames,
  formatBytes,
  formatCount,
  formatDate,
  formatDateTime,
  formatDuration,
} from "../format";
import { describeError, strings } from "../i18n";
import {
  describeProblem,
  reportCsv,
  reportFileName,
  reportText,
  sourceOf,
  summaryLine,
  taskTitle,
  totals,
} from "../report";
import { plainText } from "../plainText";

const t = strings.clean;

/** 한 번에 그리는 그룹 수. 더 보기로 늘린다. */
const GROUP_PAGE = 100;

/** 한 번에 그리는 분류 항목 수. */
const FILE_PAGE = 300;

type WorkKind = "scan" | "cross" | "preset" | "run" | "undo";

type Stage =
  | {
      name: "working";
      kind: WorkKind;
      progress: Progress | null;
    }
  | { name: "preview"; plan: Plan }
  | { name: "result"; report: RunReport; undo: UndoReport | null };

/** 디렉터리 하나에서 작업별로 수행할 변경. 미리보기의 요약에 쓴다. (FR-0006-10) */
type TaskCount = {
  task: Task;
  count: number;
  reclaimBytes: number;
  /** 휴지통으로 보낼 파일 수. 앱에서 되돌릴 수 없는 변경이다. */
  trashed: number;
};

/**
 * 빠른 실행이 미리보기 없이 실행하는 변경 건수의 한도. 넘으면 미리보기에서 멈춘다.
 * (FR-0006-14)
 */
const QUICK_RUN_LIMIT = 100;

type Props = {
  directoryIds: string[];
  /**
   * 저장하지 않은 프리셋으로 디렉터리 하나를 살펴보기만 한다. 고치거나 실행할 수 없다.
   * (FR-0002-27) 이때 `directoryIds`는 쓰지 않는다.
   */
  preview?: { directoryId: string; preset: Preset };
  /**
   * 살펴본 뒤 미리보기를 건너뛰고 바로 실행한다. (FR-0006-14) 사용자가 손대지 않은 계획
   * 그대로 실행하므로 "확인 필요" 항목은 빠진다. 디렉터리가 서로 겹치면 미리보기에서 멈춘다.
   */
  quick?: boolean;
  /** 살펴보기를 시작하지 못했을 때 알린다. 주면 흐름은 오류를 직접 보여주지 않는다. */
  onFailed?: (message: string) => void;
  /** 흐름을 끝내고 디렉터리 리스트로 돌아간다. */
  onClose: () => void;
  onShowHistory: (runId: string) => void;
};

/** 중복 그룹과 버전 그룹을 같은 모양으로 그리기 위한 형태. */
type GroupView = {
  task: Task;
  id: string;
  included: boolean;
  keep: string[];
  title: string;
  /** 체크박스의 접근성 이름. */
  label: string;
  warning: string | null;
  notes: string[];
  rows: {
    path: string;
    name: string;
    size: number;
    detail: string;
    /** 제거될 때 옮겨 갈 이름. */
    target: string | null;
    /** 이 파일만 처리 방식이 다르면 그 이름. 디렉터리 사이의 중복에서 쓴다. */
    removalLabel?: string;
  }[];
};

/** 디렉터리 기준 상대 경로로 보여준다. */
const relativeTo = (root: string) => (path: string) =>
  path.startsWith(root) ? path.slice(root.length + 1) : path;

function duplicateView(group: DuplicateGroup, root: string): GroupView {
  const first =
    group.files.find((f) => group.keep.includes(f.path)) ?? group.files[0];
  const relative = relativeTo(root);
  return {
    task: "dedupe",
    id: group.id,
    included: group.included,
    keep: group.keep,
    title: t.groupTitle(
      first.name,
      formatCount(group.files.length - 1),
      formatBytes(group.size),
    ),
    label: t.groupLabel(first.name),
    warning: null,
    notes: [],
    rows: group.files.map((file) => ({
      path: file.path,
      name: relative(file.path),
      size: file.size,
      detail: formatDate(file.modifiedMs),
      target: null,
    })),
  };
}

function versionView(
  group: VersionGroup,
  archives: boolean,
  root: string,
): GroupView {
  const relative = relativeTo(root);
  const name =
    group.extension === null
      ? group.baseName
      : `${group.baseName} (.${group.extension})`;
  const notes: string[] = [];
  if (group.needsReview) {
    // 이름으로 판단한 최신본과, 실제로 가장 나중에 수정된 파일.
    const latest = group.files[group.files.length - 1];
    const later = group.files.reduce((a, b) =>
      b.modifiedMs > a.modifiedMs ? b : a,
    );
    notes.push(t.reviewHint(latest.name, later.name));
  }
  const renamed = group.included ? renamedLatest(group) : null;
  if (renamed !== null) {
    notes.push(t.renameHint(renamed.name, renamed.strippedName!));
  }
  return {
    task: "versions",
    id: group.id,
    included: group.included,
    keep: group.keep,
    title: t.versionGroupTitle(name, formatCount(group.files.length)),
    label: t.groupLabel(name),
    warning: group.needsReview ? t.needsReview : null,
    notes,
    // 최신본을 맨 위에 둔다.
    rows: [...group.files].reverse().map((file) => ({
      path: file.path,
      // 하위 폴더의 그룹은 어느 폴더인지 보이게 한다.
      name: relative(file.path),
      size: file.size,
      detail: [
        t.order(formatCount(file.order)),
        t.modified(formatDateTime(file.modifiedMs)),
        file.createdMs === null
          ? null
          : t.created(formatDateTime(file.createdMs)),
        formatBytes(file.size),
      ]
        .filter(Boolean)
        .join(" · "),
      target: archives ? file.archivedName : null,
    })),
  };
}

type TaskView = {
  task: Task;
  title: string;
  removal: Removal;
  groups: GroupView[];
  empty: string;
  /** 이번 실행에서 이 작업을 수행하는가. */
  enabled: boolean;
};

function taskViews(directory: DirectoryPlan): TaskView[] {
  const views: TaskView[] = [];
  if (directory.dedupe) {
    views.push({
      task: "dedupe",
      title: t.dedupeTitle,
      removal: directory.dedupe.removal,
      groups: directory.dedupe.groups.map((group) =>
        duplicateView(group, directory.path),
      ),
      empty: t.nothing,
      enabled: !directory.excludedTasks.includes("dedupe"),
    });
  }
  if (directory.versions) {
    const archives = directory.versions.removal.kind === "archive";
    views.push({
      task: "versions",
      title: t.versionsTitle,
      removal: directory.versions.removal,
      groups: directory.versions.groups.map((group) =>
        versionView(group, archives, directory.path),
      ),
      empty: t.nothingVersions,
      enabled: !directory.excludedTasks.includes("versions"),
    });
  }
  return views;
}

/** 하나만 남길 때, 표기를 떼고 이름을 바꿀 최신본. */
function renamedLatest(group: VersionGroup) {
  const kept = group.files.filter((file) => group.keep.includes(file.path));
  return kept.length === 1 && kept[0].strippedName !== null ? kept[0] : null;
}

/** 그룹에서 제거될 파일. */
const removedRows = (group: GroupView) =>
  group.rows.filter((row) => !group.keep.includes(row.path));

/** 실행할 분류 항목. 건너뛰기로 정해진 충돌은 포함 여부와 무관하게 실행하지 않는다. */
const isUnmovable = (move: ClassifyMove) =>
  move.conflict === "skipped" || move.conflict === "blocked";

const isActiveMove = (move: ClassifyMove) =>
  move.included && !isUnmovable(move);

/** 작업별로 수행할 변경의 수와 휴지통으로 보내 확보할 용량. 끈 작업은 0건이다. */
function taskCounts(directory: DirectoryPlan): TaskCount[] {
  const off = (task: Task) => directory.excludedTasks.includes(task);
  const counts: TaskCount[] = [];
  const removal = (
    task: Task,
    kind: Removal["kind"],
    removed: { size: number }[],
    renames = 0,
  ) =>
    counts.push({
      task,
      count: off(task) ? 0 : removed.length + renames,
      reclaimBytes:
        !off(task) && kind === "trash"
          ? removed.reduce((sum, file) => sum + file.size, 0)
          : 0,
      trashed: !off(task) && kind === "trash" ? removed.length : 0,
    });

  if (directory.dedupe) {
    const { removal: to, groups } = directory.dedupe;
    removal(
      "dedupe",
      to.kind,
      groups
        .filter((group) => group.included)
        .flatMap((group) =>
          group.files.filter((file) => !group.keep.includes(file.path)),
        ),
    );
  }
  if (directory.versions) {
    const groups = directory.versions.groups.filter((group) => group.included);
    removal(
      "versions",
      directory.versions.removal.kind,
      groups.flatMap((group) =>
        group.files.filter((file) => !group.keep.includes(file.path)),
      ),
      // 남긴 최신본의 이름을 바꾸는 것도 변경 한 건이다.
      groups.filter((group) => renamedLatest(group) !== null).length,
    );
  }
  if (directory.classify) {
    const moving = directory.classify.moves.filter(isActiveMove);
    // 대상 폴더에 같은 내용이 있는 파일은 옮기지 않고 치운다.
    const duplicates = moving.filter((move) => move.conflict === "duplicate");
    counts.push({
      task: "classify",
      count: off("classify") ? 0 : moving.length,
      reclaimBytes:
        !off("classify") && directory.classify.duplicates?.kind === "trash"
          ? duplicates.reduce((sum, move) => sum + move.file.size, 0)
          : 0,
      trashed:
        !off("classify") && directory.classify.duplicates?.kind === "trash"
          ? duplicates.length
          : 0,
    });
  }
  return counts;
}

const isRunning = (directory: DirectoryPlan) =>
  directory.included && directory.skipped === null;

/** 디렉터리 사이의 중복 탐지에 참여하는 디렉터리: 실행에 포함되어 있고 중복 제거를 한다. */
const joinsCross = (directory: DirectoryPlan) =>
  isRunning(directory) &&
  directory.dedupe !== null &&
  !directory.excludedTasks.includes("dedupe");

/** 디렉터리 사이의 중복으로 치울 파일과, 그 파일이 있는 디렉터리의 처리 방식. */
function crossRemovals(plan: Plan) {
  return (plan.cross?.groups ?? [])
    .filter((group) => group.included)
    .flatMap((group) =>
      group.files.filter((file) => !group.keep.includes(file.path)),
    )
    .flatMap((file) => {
      const removal = plan.directories.find(
        (d) => d.directoryId === file.directoryId && joinsCross(d),
      )?.dedupe?.removal;
      return removal === undefined ? [] : [{ file, removal }];
    });
}

/** 실행하면 수행할 변경의 수와 확보할 용량. */
function planTotals(plan: Plan) {
  const counts = plan.directories.filter(isRunning).flatMap(taskCounts);
  const cross = crossRemovals(plan);
  return {
    count: counts.reduce((sum, item) => sum + item.count, cross.length),
    trashed: counts.reduce(
      (sum, item) => sum + item.trashed,
      cross.filter(({ removal }) => removal.kind === "trash").length,
    ),
    reclaimBytes: counts.reduce(
      (sum, item) => sum + item.reclaimBytes,
      cross
        .filter(({ removal }) => removal.kind === "trash")
        .reduce((sum, { file }) => sum + file.size, 0),
    ),
  };
}

/** 디렉터리 사이의 중복 그룹을 다른 그룹과 같은 모양으로 그린다. */
function crossView(group: CrossGroup, plan: Plan): GroupView {
  const first =
    group.files.find((file) => group.keep.includes(file.path)) ??
    group.files[0];
  return {
    task: "dedupe",
    id: group.id,
    included: group.included,
    keep: group.keep,
    title: t.groupTitle(
      first.name,
      formatCount(group.files.length - 1),
      formatBytes(group.size),
    ),
    label: t.groupLabel(first.name),
    warning: null,
    notes: [],
    rows: group.files.map((file) => {
      const directory = plan.directories.find(
        (d) => d.directoryId === file.directoryId,
      );
      const inside =
        directory === undefined
          ? file.path
          : `${directory.alias}/${relativeTo(directory.path)(file.path)}`;
      return {
        path: file.path,
        name: inside,
        size: file.size,
        detail: formatDate(file.modifiedMs),
        target: null,
        removalLabel:
          directory?.dedupe?.removal.kind === "archive" ? t.archive : t.trash,
      };
    }),
  };
}

/** 사용자가 확인해야 해서 기본 실행 대상에서 빠져 있는 그룹의 수. (FR-0006-12) */
const reviewCount = (directory: DirectoryPlan) =>
  directory.excludedTasks.includes("versions")
    ? 0
    : (directory.versions?.groups.filter(
        (group) => group.needsReview && !group.included,
      ).length ?? 0);

/** 살펴보기만 하는 미리보기인가. 그러면 고치는 입력을 모두 막는다. (FR-0002-27) */
const ReadOnly = createContext(false);

/** 파일을 열지 못했을 때 알릴 곳. */
const FileError = createContext<(message: string | null) => void>(() => {});

export function CleanupFlow({
  directoryIds,
  preview,
  quick = false,
  onFailed,
  onClose,
  onShowHistory,
}: Props) {
  const readOnly = preview !== undefined;
  const [stage, setStage] = useState<Stage>({
    name: "working",
    kind: "scan",
    progress: null,
  });
  const [error, setError] = useState<string | null>(null);
  const [cancelling, setCancelling] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  /** 빠른 실행에 대해 알릴 것: 미리보기에서 멈춘 이유나, 실행하지 않고 남긴 항목. */
  const [quickNote, setQuickNote] = useState<string | null>(null);
  const started = useRef(false);
  /** 사용자가 취소를 눌렀는가. 빠른 실행이 취소 뒤에 실행으로 넘어가지 않게 한다. */
  const cancelRequested = useRef(false);
  /** 이번 실행에 한해 골라 쓸 수 있는 프리셋. 읽지 못하면 바꿀 수 없을 뿐이다. */
  const [presets, setPresets] = useState<Preset[]>([]);
  /** 계획 편집을 코어에 보내고 응답을 기다리는 중인가. */
  const editing = useRef(false);
  const [busy, setBusy] = useState(false);

  const onProgress = (kind: WorkKind) => (progress: Progress) =>
    setStage((current) =>
      current.name === "working"
        ? { name: "working", kind, progress }
        : current,
    );

  useEffect(() => {
    // 개발 모드의 이중 마운트에서 스캔을 두 번 시작하지 않는다.
    if (started.current) return;
    started.current = true;
    if (!readOnly)
      api
        .listPresets()
        .then(setPresets)
        .catch(() => setPresets([]));
    const scan =
      preview === undefined
        ? api.createPlan(directoryIds, onProgress("scan"))
        : api.previewPreset(
            preview.directoryId,
            preview.preset,
            onProgress("scan"),
          );
    scan
      .then((plan) => {
        // 살펴보기가 끝나는 순간에 누른 취소는 코어에 닿지 않는다. 미리보기가 있으면
        // 거기서 멈추지만 빠른 실행은 그대로 실행해 버리므로 여기서 그만둔다.
        if (quick && !readOnly && cancelRequested.current) {
          api.discardPlan(plan.id).catch(() => {});
          onClose();
          return;
        }
        const totals = planTotals(plan);
        if (quick && !readOnly && totals.count > 0) {
          // 보지 않고 실행하기에는 무거운 계획은 미리보기에서 멈춘다. (FR-0006-14)
          const reasons = [
            // 겹치는 디렉터리는 사용자가 보고 정해야 한다. (FR-0006-06)
            plan.overlaps.length > 0 ? t.quickStopOverlap : null,
            totals.trashed > 0
              ? t.quickStopTrash(formatCount(totals.trashed))
              : null,
            totals.count > QUICK_RUN_LIMIT
              ? t.quickStopMany(
                  formatCount(totals.count),
                  formatCount(QUICK_RUN_LIMIT),
                )
              : null,
          ].filter((reason) => reason !== null);
          if (reasons.length > 0) {
            setQuickNote(t.quickStopped(reasons.join(" ")));
          } else {
            const running = plan.directories.filter(isRunning);
            const review = running.reduce(
              (sum, directory) => sum + reviewCount(directory),
              0,
            );
            // 미리보기라면 보였을, 옮기지 못하는 항목.
            const unmoved = running
              .filter(
                (directory) => !directory.excludedTasks.includes("classify"),
              )
              .flatMap((directory) => directory.classify?.moves ?? [])
              .filter((move) => move.included && isUnmovable(move)).length;
            const notes = [
              review > 0 ? t.quickReviewLeft(formatCount(review)) : null,
              unmoved > 0 ? t.quickUnmoved(formatCount(unmoved)) : null,
            ].filter((note) => note !== null);
            setQuickNote(notes.length > 0 ? notes.join(" ") : null);
            void execute(plan);
            return;
          }
        }
        setStage({ name: "preview", plan });
      })
      .catch((e: unknown) => {
        if (isApiError(e) && e.code === "cancelled") onClose();
        else if (onFailed) onFailed(describeError(e));
        else setError(describeError(e));
      });
    // eslint-disable-next-line react-hooks/exhaustive-deps -- 마운트 시 한 번만 스캔한다
  }, []);

  function cancel() {
    cancelRequested.current = true;
    setCancelling(true);
    api.cancelJob().catch((e: unknown) => setError(describeError(e)));
  }

  async function edit(plan: Plan, change: PlanEdit) {
    // 편집은 하나씩 반영한다. 반영되기 전에 실행하거나 다시 고치면 화면의 계획과
    // 코어의 계획이 어긋날 수 있다.
    if (editing.current) return;
    editing.current = true;
    setBusy(true);
    setError(null);
    try {
      setStage({
        name: "preview",
        plan: await api.updatePlan(plan.id, change),
      });
      // 빠른 실행을 멈춘 까닭은 고치기 전 계획의 것이다. 고친 뒤에는 맞지 않을 수 있다.
      setQuickNote(null);
    } catch (e) {
      setError(describeError(e));
    } finally {
      editing.current = false;
      setBusy(false);
    }
  }

  async function findCross(plan: Plan) {
    setError(null);
    setCancelling(false);
    setStage({ name: "working", kind: "cross", progress: null });
    try {
      const found = await api.findCrossDuplicates(plan.id, onProgress("cross"));
      setStage({ name: "preview", plan: found });
    } catch (e) {
      // 취소했거나 실패해도 계획은 그대로다. 미리보기로 돌아간다.
      if (!(isApiError(e) && e.code === "cancelled"))
        setError(describeError(e));
      setStage({ name: "preview", plan });
    }
  }

  /** 디렉터리 하나를 이번 실행에 한해 다른 프리셋으로 다시 살펴본다. (FR-0006-05) */
  async function swapPreset(plan: Plan, directoryId: string, presetId: string) {
    setError(null);
    setCancelling(false);
    setStage({ name: "working", kind: "preset", progress: null });
    try {
      const swapped = await api.swapPlanPreset(
        plan.id,
        directoryId,
        presetId,
        onProgress("preset"),
      );
      setStage({ name: "preview", plan: swapped });
    } catch (e) {
      // 취소했거나 실패해도 계획은 그대로다. 미리보기로 돌아간다.
      if (!(isApiError(e) && e.code === "cancelled"))
        setError(describeError(e));
      setStage({ name: "preview", plan });
    }
  }

  async function execute(plan: Plan) {
    setError(null);
    cancelRequested.current = false;
    setCancelling(false);
    setStage({ name: "working", kind: "run", progress: null });
    try {
      const report = await api.executePlan(plan.id, onProgress("run"));
      setStage({ name: "result", report, undo: null });
    } catch (e) {
      // 시작하지 못했으면 미리보기로 돌아가 다시 시도하거나 닫을 수 있게 한다.
      setQuickNote(null);
      setError(describeError(e));
      setStage({ name: "preview", plan });
    }
  }

  async function undo(report: RunReport) {
    setError(null);
    setCancelling(false);
    setNotice(null);
    setStage({ name: "working", kind: "undo", progress: null });
    try {
      const result = await api.undoRun(report.run.id, null, onProgress("undo"));
      setStage({
        name: "result",
        report: { ...report, run: result.run },
        undo: result,
      });
    } catch (e) {
      setError(describeError(e));
      setStage({ name: "result", report, undo: null });
    }
  }

  async function exportReport(report: RunReport, format: "txt" | "csv") {
    setError(null);
    setNotice(null);
    try {
      const contents =
        format === "txt"
          ? reportText(report)
          : reportCsv(report.run, await api.historyEntries(report.run.id));
      const saved = await api.saveReport(
        reportFileName(report.run, format),
        contents,
      );
      if (saved) setNotice(t.exported);
    } catch (e) {
      setError(describeError(e));
    }
  }

  function close(plan?: Plan) {
    // 살펴보기만 한 계획은 코어에 보관되어 있지 않다.
    if (plan && !readOnly) api.discardPlan(plan.id).catch(() => {});
    onClose();
  }

  return (
    <section className="page flow">
      {error !== null && (
        <>
          <p className="banner error" role="alert">
            {error}
          </p>
          {stage.name === "working" && (
            <button type="button" onClick={() => close()}>
              {t.close}
            </button>
          )}
        </>
      )}
      {stage.name === "working" && error === null && (
        <Working
          kind={stage.kind}
          progress={stage.progress}
          cancelling={cancelling}
          onCancel={cancel}
        />
      )}
      {stage.name === "preview" && (
        <ReadOnly.Provider value={readOnly}>
          <FileError.Provider value={setError}>
            {quickNote !== null && (
              <p className="banner warning" role="status">
                {quickNote}
              </p>
            )}
            <Preview
              plan={stage.plan}
              busy={busy}
              presets={presets}
              onSwapPreset={(directoryId, presetId) =>
                void swapPreset(stage.plan, directoryId, presetId)
              }
              onEdit={(change) => void edit(stage.plan, change)}
              onClose={() => close(stage.plan)}
              onFindCross={() => void findCross(stage.plan)}
              onExecute={() => {
                setQuickNote(null);
                void execute(stage.plan);
              }}
            />
          </FileError.Provider>
        </ReadOnly.Provider>
      )}
      {stage.name === "result" && (
        <Result
          report={stage.report}
          undo={stage.undo}
          notice={notice}
          quickNote={quickNote}
          onExport={(format) => void exportReport(stage.report, format)}
          onUndo={() => void undo(stage.report)}
          onShowHistory={() => onShowHistory(stage.report.run.id)}
          onClose={() => close()}
        />
      )}
    </section>
  );
}

function Working(props: {
  kind: WorkKind;
  progress: Progress | null;
  cancelling: boolean;
  onCancel: () => void;
}) {
  const { kind, progress } = props;
  const title = {
    scan: t.scanning,
    cross: t.crossSearching,
    preset: t.rescanning,
    run: t.running,
    undo: t.undoing,
  }[kind];
  let detail = "";
  if (progress?.stage === "scan") {
    detail = t.scanFiles(formatCount(progress.done));
  } else if (progress?.stage === "hash") {
    detail = t.hashing(
      formatBytes(progress.bytesDone),
      formatBytes(progress.bytesTotal),
    );
  } else if (progress) {
    detail = `${formatCount(progress.done)} / ${formatCount(progress.total)}`;
  }
  // 스캔은 전체를 모르므로 진행 막대를 채우지 않는다.
  const [value, max] =
    progress?.stage === "hash"
      ? [progress.bytesDone, progress.bytesTotal]
      : [progress?.done ?? 0, progress?.total ?? 0];

  return (
    <div className="working">
      <h1>{title}</h1>
      <progress aria-label={title} {...(max > 0 ? { value, max } : {})} />
      <p>{detail}</p>
      <p className="muted">
        {[
          progress?.directory,
          progress?.task && taskTitle[progress.task],
          progress?.current,
        ]
          .filter(Boolean)
          .join(" › ")}
      </p>
      <button
        type="button"
        disabled={props.cancelling}
        onClick={props.onCancel}
      >
        {props.cancelling ? t.cancelling : t.cancel}
      </button>
    </div>
  );
}

function Preview(props: {
  plan: Plan;
  /** 편집을 반영하는 중이면 고치거나 실행할 수 없다. */
  busy: boolean;
  presets: Preset[];
  onSwapPreset: (directoryId: string, presetId: string) => void;
  onEdit: (edit: PlanEdit) => void;
  onClose: () => void;
  onFindCross: () => void;
  onExecute: () => void;
}) {
  const { plan } = props;
  const readOnly = useContext(ReadOnly);
  const { count, reclaimBytes } = planTotals(plan);
  const hasChanges =
    plan.directories.some(
      (directory) =>
        taskViews(directory).some((view) => view.groups.length > 0) ||
        (directory.classify?.moves.length ?? 0) > 0,
    ) || (plan.cross?.groups.length ?? 0) > 0;
  const alias = (id: string) =>
    plan.directories.find((d) => d.directoryId === id)?.alias ?? id;
  const single = plan.directories.length === 1;
  const runs = (id: string) =>
    plan.directories.find((d) => d.directoryId === id)?.included ?? false;

  return (
    <>
      <header className="page-header">
        <h1>{t.planTitle}</h1>
        <span className="muted">
          {t.planTotal(formatCount(count))}
          {reclaimBytes > 0 && ` · ${t.reclaim(formatBytes(reclaimBytes))}`}
        </span>
      </header>
      <fieldset className="flow-body" disabled={props.busy}>
        {readOnly && <p className="banner">{t.readOnlyHint}</p>}
        {plan.overlaps
          // 한쪽을 실행에서 빼면 겹치지 않는다.
          .filter(({ outer, inner }) => runs(outer) && runs(inner))
          .map(({ outer, inner }) => (
            <p
              key={`${outer}/${inner}`}
              className="banner warning"
              role="alert"
            >
              {t.overlap(alias(outer), alias(inner))}
            </p>
          ))}
        {!readOnly && plan.directories.filter(joinsCross).length > 1 && (
          <CrossSection
            plan={plan}
            onFind={props.onFindCross}
            onEdit={props.onEdit}
          />
        )}
        {plan.directories.map((directory) => (
          <DirectorySection
            key={directory.directoryId}
            directory={directory}
            // 디렉터리가 하나뿐이면 디렉터리 단위 제외는 닫기와 같으므로 숨긴다.
            single={single}
            presets={props.presets}
            onSwapPreset={(presetId) =>
              props.onSwapPreset(directory.directoryId, presetId)
            }
            onEdit={props.onEdit}
          />
        ))}
      </fieldset>
      <footer className="flow-footer">
        <button type="button" onClick={props.onClose}>
          {t.close}
        </button>
        {hasChanges && !readOnly && (
          <button
            type="button"
            className="primary"
            disabled={count === 0 || props.busy}
            onClick={props.onExecute}
          >
            {t.execute(formatCount(count))}
          </button>
        )}
      </footer>
    </>
  );
}

/** 디렉터리 사이의 중복. 찾으라고 해야 찾는다. (FR-0004-06) */
function CrossSection(props: {
  plan: Plan;
  onFind: () => void;
  onEdit: (edit: PlanEdit) => void;
}) {
  const { plan } = props;
  const [shown, setShown] = useState(GROUP_PAGE);
  const groups = plan.cross?.groups ?? [];

  return (
    <section className="plan-directory" aria-label={t.crossTitle}>
      <h2>{t.crossTitle}</h2>
      {plan.cross === null && (
        <p className="plan-summary">
          <span className="muted">{t.crossHint}</span>
          <button type="button" onClick={props.onFind}>
            {t.crossFind}
          </button>
        </p>
      )}
      {plan.cross !== null && groups.length === 0 && (
        <p className="muted">{t.crossNone}</p>
      )}
      {groups.length > 0 && (
        <>
          <p className="muted">
            {t.crossSummary(formatCount(crossRemovals(plan).length))}{" "}
            {t.crossStale}
          </p>
          {groups.slice(0, shown).map((group) => (
            <GroupCard
              key={group.id}
              group={crossView(group, plan)}
              removalLabel={t.trash}
              onInclude={(included) =>
                props.onEdit({
                  kind: "crossGroup",
                  groupId: group.id,
                  included,
                })
              }
              onKeep={(keep) =>
                props.onEdit({ kind: "crossKeep", groupId: group.id, keep })
              }
            />
          ))}
          {groups.length > shown && (
            <button type="button" onClick={() => setShown(shown + GROUP_PAGE)}>
              {t.moreGroups(formatCount(groups.length - shown))}
            </button>
          )}
        </>
      )}
    </section>
  );
}

function DirectorySection(props: {
  directory: DirectoryPlan;
  /** 이 계획의 유일한 디렉터리인가. 그러면 요약 없이 상세를 바로 보여준다. */
  single: boolean;
  presets: Preset[];
  onSwapPreset: (presetId: string) => void;
  onEdit: (edit: PlanEdit) => void;
}) {
  const { directory, onEdit } = props;
  const { directoryId } = directory;
  const readOnly = useContext(ReadOnly);
  const [open, setOpen] = useState(props.single);
  const counts = taskCounts(directory);
  const total = counts.reduce((sum, item) => sum + item.count, 0);
  const reclaimBytes = counts.reduce((sum, item) => sum + item.reclaimBytes, 0);
  const review = reviewCount(directory);
  const toggleTask = (task: Task) => (included: boolean) =>
    onEdit({ kind: "task", directoryId, task, included });

  return (
    <section className="plan-directory" aria-label={directory.alias}>
      <h2>
        {!props.single && directory.skipped === null ? (
          <label className="check">
            <input
              type="checkbox"
              aria-label={t.includeDirectory(directory.alias)}
              checked={directory.included}
              disabled={readOnly}
              onChange={(event) =>
                onEdit({
                  kind: "directory",
                  directoryId,
                  included: event.target.checked,
                })
              }
            />
            {directory.alias}
          </label>
        ) : (
          directory.alias
        )}
        {!props.single && review > 0 && (
          <span className="badge warning">
            {t.reviewCount(formatCount(review))}
          </span>
        )}
      </h2>
      {directory.skipped !== null && (
        <p className="muted">{t.skipDirectory[directory.skipped]}</p>
      )}
      {!readOnly &&
        directory.preset !== null &&
        directory.skipped !== "unavailable" && (
          <PresetChoice
            alias={directory.alias}
            current={directory.preset}
            presets={props.presets}
            onSwap={props.onSwapPreset}
          />
        )}
      {!props.single && directory.skipped === null && (
        <p className="plan-summary">
          <span>
            {!directory.included
              ? t.excludedDirectory
              : total === 0
                ? t.nothingToDo
                : [
                    ...counts.map((item) =>
                      t.taskCount(
                        taskTitle[item.task],
                        formatCount(item.count),
                      ),
                    ),
                    reclaimBytes > 0 && t.reclaim(formatBytes(reclaimBytes)),
                  ]
                    .filter(Boolean)
                    .join(" · ")}
          </span>
          <button
            type="button"
            className="link"
            aria-expanded={open}
            aria-label={t.expand(directory.alias)}
            onClick={() => setOpen(!open)}
          >
            {open ? t.hideDetails : t.showDetails}
          </button>
        </p>
      )}
      {open &&
        taskViews(directory).map((view) => (
          <TaskSection
            key={view.task}
            view={view}
            active={directory.included}
            onToggle={toggleTask(view.task)}
            onInclude={(groupId, included) =>
              onEdit({
                kind: "group",
                directoryId,
                task: view.task,
                groupId,
                included,
              })
            }
            onKeep={(groupId, keep) =>
              onEdit({
                kind: "keep",
                directoryId,
                task: view.task,
                groupId,
                keep,
              })
            }
          />
        ))}
      {open && directory.classify && (
        <ClassifySection
          plan={directory.classify}
          active={directory.included}
          enabled={!directory.excludedTasks.includes("classify")}
          onToggle={toggleTask("classify")}
          onEdit={(edit) => onEdit({ ...edit, directoryId })}
        />
      )}
    </section>
  );
}

/** 작업 제목과, 이번 실행에서 그 작업을 켜고 끄는 체크박스. (FR-0006-05/11) */
/**
 * 이번 실행에 쓸 프리셋. 고른 뒤 버튼을 눌러야 다시 살펴본다. 키보드로 목록을 넘기는
 * 것만으로 편집이 사라지지 않게 한다. (FR-0006-05)
 */
function PresetChoice(props: {
  alias: string;
  current: NonNullable<DirectoryPlan["preset"]>;
  presets: Preset[];
  onSwap: (presetId: string) => void;
}) {
  const { current } = props;
  const [choice, setChoice] = useState(current.id);
  const hint = useId();

  return (
    <p className="plan-preset">
      <label>
        {t.presetForRun}
        <select
          aria-label={t.presetForRunLabel(props.alias)}
          aria-describedby={choice !== current.id ? hint : undefined}
          value={choice}
          disabled={props.presets.length === 0}
          onChange={(event) => setChoice(event.target.value)}
        >
          {/* 목록을 읽지 못했거나 그 사이 지워진 프리셋도 이름은 보여준다. */}
          {!props.presets.some((preset) => preset.id === current.id) && (
            <option value={current.id}>{current.name}</option>
          )}
          {props.presets.map((preset) => (
            <option key={preset.id} value={preset.id}>
              {preset.name}
            </option>
          ))}
        </select>
      </label>
      {current.temporary && <span className="badge">{t.presetTemporary}</span>}
      {choice !== current.id && (
        <>
          <button type="button" onClick={() => props.onSwap(choice)}>
            {t.presetSwap}
          </button>
          <span id={hint} className="muted">
            {t.presetForRunHint}
          </span>
        </>
      )}
    </p>
  );
}

function TaskHeading(props: {
  title: string;
  enabled: boolean;
  /** 디렉터리가 실행에서 빠져 있으면 고칠 수 없다. */
  active: boolean;
  onToggle: (included: boolean) => void;
  children?: React.ReactNode;
}) {
  const readOnly = useContext(ReadOnly);
  return (
    <h3>
      <label className="check">
        <input
          type="checkbox"
          aria-label={t.includeTask(props.title)}
          checked={props.enabled}
          disabled={!props.active || readOnly}
          onChange={(event) => props.onToggle(event.target.checked)}
        />
        {props.title}
      </label>
      {!props.enabled && <span className="badge">{t.taskOff}</span>}
      {props.children}
    </h3>
  );
}

type ClassifyEdit =
  | { kind: "move"; moveId: string; included: boolean }
  | { kind: "target"; moveId: string; folder: string };

function ClassifySection(props: {
  plan: ClassifyPlan;
  active: boolean;
  enabled: boolean;
  onToggle: (included: boolean) => void;
  onEdit: (edit: ClassifyEdit) => void;
}) {
  const { plan } = props;
  const shows = props.active && props.enabled;
  const [shown, setShown] = useState(FILE_PAGE);
  const moving = plan.moves.filter(isActiveMove);
  const summary = [
    t.movesSummary(formatCount(moving.length)),
    plan.newFolders.length > 0 &&
      t.newFoldersSummary(formatCount(plan.newFolders.length)),
    plan.unmatchedCount > 0 &&
      t.unmatchedSummary(formatCount(plan.unmatchedCount)),
    plan.recentCount > 0 && t.recentSummary(formatCount(plan.recentCount)),
  ].filter(Boolean);

  // 대상 폴더별로 묶는다. (FR-0005-25)
  const folders = new Map<string, ClassifyMove[]>();
  for (const move of plan.moves.slice(0, shown)) {
    folders.set(move.folder, [...(folders.get(move.folder) ?? []), move]);
  }
  /** 그 폴더로 실제로 갈 파일 수. */
  const total = (folder: string) =>
    moving.filter((move) => move.folder === folder).length;

  return (
    <section className="plan-task" aria-label={t.classifyTitle}>
      <TaskHeading
        title={t.classifyTitle}
        enabled={props.enabled}
        active={props.active}
        onToggle={props.onToggle}
      />
      {plan.moves.length + plan.unmatchedCount + plan.recentCount === 0 ? (
        <p className="muted">{t.nothingClassify}</p>
      ) : (
        <p className="muted">{summary.join(" · ")}</p>
      )}
      {shows &&
        [...folders.entries()]
          .sort(([a], [b]) => compareNames(a, b))
          .map(([folder, moves]) => (
            <details key={folder} className="group" open>
              <summary className="group-title">
                {t.folderTitle(folder, formatCount(total(folder)))}
                {plan.newFolders.includes(folder) && (
                  <span className="badge">{t.newFolder}</span>
                )}
              </summary>
              <ul>
                {moves.map((move) => (
                  <MoveRow
                    key={move.id}
                    move={move}
                    duplicates={plan.duplicates}
                    onEdit={props.onEdit}
                  />
                ))}
              </ul>
            </details>
          ))}
      {shows && plan.moves.length > shown && (
        <button type="button" onClick={() => setShown(shown + FILE_PAGE)}>
          {t.moreFiles(formatCount(plan.moves.length - shown))}
        </button>
      )}
    </section>
  );
}

function MoveRow(props: {
  move: ClassifyMove;
  duplicates: Removal | null;
  onEdit: (edit: ClassifyEdit) => void;
}) {
  const { move } = props;
  const readOnly = useContext(ReadOnly);
  /** 대상 폴더를 고치는 중이면 입력 중인 값. */
  const [folder, setFolder] = useState<string | null>(null);
  const hint = {
    renamed: `→ ${move.name} · ${t.renamedHint}`,
    skipped: t.skippedHint,
    blocked: t.blockedHint,
    duplicate:
      props.duplicates?.kind === "archive"
        ? t.duplicateArchiveHint
        : t.duplicateTrashHint,
  };

  return (
    <li className={isActiveMove(move) ? "kept" : "removed"}>
      <label className="check">
        <input
          type="checkbox"
          aria-label={t.moveLabel(move.file.name)}
          checked={isActiveMove(move)}
          disabled={isUnmovable(move) || readOnly}
          onChange={(event) =>
            props.onEdit({
              kind: "move",
              moveId: move.id,
              included: event.target.checked,
            })
          }
        />
      </label>
      <span className="name" title={move.file.path}>
        {move.file.name}
        {move.conflict !== null && (
          <span className="target"> {hint[move.conflict]}</span>
        )}
      </span>
      {readOnly ? (
        <span />
      ) : folder === null ? (
        <button
          type="button"
          className="link"
          aria-label={`${move.file.name} ${t.changeFolder}`}
          onClick={() => setFolder(move.folder)}
        >
          {t.changeFolder}
        </button>
      ) : (
        <form
          className="inline-form"
          onSubmit={(event) => {
            event.preventDefault();
            props.onEdit({ kind: "target", moveId: move.id, folder });
            setFolder(null);
          }}
        >
          <input
            {...plainText}
            aria-label={t.changeFolderLabel(move.file.name)}
            value={folder}
            autoFocus
            onChange={(event) => setFolder(event.target.value)}
          />
          <button type="submit">{t.apply}</button>
          <button type="button" onClick={() => setFolder(null)}>
            {t.cancel}
          </button>
        </form>
      )}
      <FileLinks path={move.file.path} name={move.file.name} />
    </li>
  );
}

function TaskSection(props: {
  view: TaskView;
  /** 디렉터리가 실행에 포함되어 있는가. */
  active: boolean;
  onToggle: (included: boolean) => void;
  onInclude: (groupId: string, included: boolean) => void;
  onKeep: (groupId: string, keep: string[]) => void;
}) {
  const { view } = props;
  const shows = props.active && view.enabled;
  const [shown, setShown] = useState(GROUP_PAGE);
  const removed = view.groups.filter((g) => g.included).flatMap(removedRows);
  const bytes = removed.reduce((sum, row) => sum + row.size, 0);
  const review = view.groups.filter((group) => group.warning !== null).length;

  return (
    <section className="plan-task" aria-label={view.title}>
      <TaskHeading
        title={view.title}
        enabled={view.enabled}
        active={props.active}
        onToggle={props.onToggle}
      >
        {review > 0 && (
          <span className="badge warning">
            {t.needsReview} {formatCount(review)}
          </span>
        )}
      </TaskHeading>
      {view.groups.length === 0 && <p className="muted">{view.empty}</p>}
      {shows && view.groups.length > 0 && (
        <p className="muted">
          {view.removal.kind === "trash"
            ? `${t.toTrash(formatCount(removed.length))} · ${t.reclaim(formatBytes(bytes))}`
            : t.toArchive(formatCount(removed.length), view.removal.folder)}
        </p>
      )}
      {shows &&
        view.groups
          .slice(0, shown)
          .map((group) => (
            <GroupCard
              key={group.id}
              group={group}
              removalLabel={view.removal.kind === "trash" ? t.trash : t.archive}
              onInclude={(included) => props.onInclude(group.id, included)}
              onKeep={(keep) => props.onKeep(group.id, keep)}
            />
          ))}
      {shows && view.groups.length > shown && (
        <button type="button" onClick={() => setShown(shown + GROUP_PAGE)}>
          {t.moreGroups(formatCount(view.groups.length - shown))}
        </button>
      )}
    </section>
  );
}

/** 지우거나 옮기기 전에 파일을 직접 확인한다. (FR-0004-23) */
function FileLinks(props: { path: string; name: string }) {
  const report = useContext(FileError);
  // 미리보기를 떠난 뒤에 도착한 오류는 알리지 않는다. 실행 화면을 가리지 않게 한다.
  const shown = useRef(true);
  useEffect(() => {
    shown.current = true;
    return () => {
      shown.current = false;
    };
  }, []);
  const run = (action: () => Promise<void>) => {
    report(null);
    action().catch((e: unknown) => {
      if (!shown.current) return;
      report(
        api.isApiError(e) && e.code === "directoryUnavailable"
          ? t.fileUnavailable(e.detail)
          : describeError(e),
      );
    });
  };

  return (
    <span className="file-links">
      <button
        type="button"
        className="link"
        aria-label={t.openFileLabel(props.name)}
        onClick={() => run(() => api.openFile(props.path))}
      >
        {t.openFile}
      </button>
      <button
        type="button"
        className="link"
        aria-label={t.revealFileLabel(props.name)}
        onClick={() => run(() => api.revealFile(props.path))}
      >
        {t.revealFile}
      </button>
    </span>
  );
}

function GroupCard(props: {
  group: GroupView;
  removalLabel: string;
  onInclude: (included: boolean) => void;
  onKeep: (keep: string[]) => void;
}) {
  const { group } = props;
  const readOnly = useContext(ReadOnly);

  return (
    <div className={group.included ? "group" : "group excluded"}>
      <label className="check group-title">
        <input
          type="checkbox"
          aria-label={group.label}
          checked={group.included}
          disabled={readOnly}
          onChange={(event) => props.onInclude(event.target.checked)}
        />
        {group.title}
        {group.warning !== null && (
          <span className="badge warning">{group.warning}</span>
        )}
      </label>
      {group.notes.map((note) => (
        <p key={note} className="group-note">
          {note}
        </p>
      ))}
      <ul>
        {group.rows.map((row) => {
          const kept = group.keep.includes(row.path);
          return (
            <li key={row.path} className={kept ? "kept" : "removed"}>
              <label className="check">
                <input
                  type="checkbox"
                  aria-label={t.keepLabel(row.name)}
                  checked={kept}
                  // 마지막으로 남은 파일은 해제할 수 없다. (FR-0004-13)
                  disabled={
                    readOnly ||
                    !group.included ||
                    (kept && group.keep.length === 1)
                  }
                  onChange={(event) =>
                    props.onKeep(
                      event.target.checked
                        ? [...group.keep, row.path]
                        : group.keep.filter((path) => path !== row.path),
                    )
                  }
                />
                <span className="tag">
                  {kept ? t.keep : (row.removalLabel ?? props.removalLabel)}
                </span>
              </label>
              <span className="name" title={row.path}>
                <span className="source">{row.name}</span>
                {!kept && row.target !== null && (
                  <span className="target">→ {row.target}</span>
                )}
              </span>
              <span className="muted">{row.detail}</span>
              <FileLinks path={row.path} name={row.name} />
            </li>
          );
        })}
      </ul>
    </div>
  );
}

function Result(props: {
  report: RunReport;
  undo: UndoReport | null;
  notice: string | null;
  /** 빠른 실행이 실행하지 않고 남긴 항목. */
  quickNote: string | null;
  onExport: (format: "txt" | "csv") => void;
  onUndo: () => void;
  onShowHistory: () => void;
  onClose: () => void;
}) {
  const { run, problems, skipped } = props.report;
  const total = totals(run);
  /** 디렉터리 경로를 뗀 이름으로 보여준다. */
  const shortName = (entry: JournalEntry) => {
    const root = run.directories.find(
      (d) => d.directoryId === entry.directoryId,
    )?.path;
    const path = sourceOf(entry);
    return root === undefined ? path : relativeTo(root)(path);
  };

  return (
    <>
      <header className="page-header">
        <h1>{run.cancelled ? t.stopped : t.finished}</h1>
        {run.finishedMs !== null && (
          <span className="muted">
            {t.duration(formatDuration(run.finishedMs - run.startedMs))}
          </span>
        )}
      </header>
      <div className="flow-body">
        <p>
          {t.resultSummary(
            formatCount(total.done),
            formatCount(total.skipped),
            formatCount(total.failed),
          )}
          {total.reclaimedBytes > 0 &&
            ` · ${t.reclaimed(formatBytes(total.reclaimedBytes))}`}
        </p>
        {run.trashed > 0 && (
          <p className="muted">{t.trashedHint(formatCount(run.trashed))}</p>
        )}
        {props.undo !== null && (
          <p className="banner">
            {t.undone(formatCount(props.undo.restored))}
            {props.undo.problems.length > 0 &&
              ` ${t.undoProblems(formatCount(props.undo.problems.length))}`}
          </p>
        )}
        {props.notice !== null && <p className="banner">{props.notice}</p>}
        {props.quickNote !== null && (
          <p className="banner warning" role="status">
            {props.quickNote}
          </p>
        )}
        <ul className="run-directories">
          {run.directories.map((directory) => {
            const own = problems.filter(
              (entry) => entry.directoryId === directory.directoryId,
            );
            return (
              <li key={directory.directoryId} aria-label={directory.alias}>
                <strong>{directory.alias}</strong>
                <span>{summaryLine(directory.summary)}</span>
                {directory.tasks.length > 0 && (
                  <span className="muted">
                    {directory.tasks
                      .map(({ task, summary }) =>
                        t.taskCount(taskTitle[task], formatCount(summary.done)),
                      )
                      .join(" · ")}
                  </span>
                )}
                {own.length > 0 && (
                  <details open>
                    <summary>{t.problems(formatCount(own.length))}</summary>
                    <ul className="problems">
                      {own.map((entry) => {
                        const [label, reason] = describeProblem(entry);
                        return (
                          <li key={entry.seq}>
                            <span className="tag">{label}</span>
                            <span className="name" title={sourceOf(entry)}>
                              {shortName(entry)}
                            </span>
                            <span className="muted">{reason}</span>
                          </li>
                        );
                      })}
                    </ul>
                  </details>
                )}
              </li>
            );
          })}
          {skipped.map((directory) => (
            <li key={directory.directoryId} aria-label={directory.alias}>
              <strong>{directory.alias}</strong>
              <span className="muted">{t.skipDirectory[directory.reason]}</span>
            </li>
          ))}
        </ul>
      </div>
      <footer className="flow-footer">
        <button type="button" onClick={() => props.onExport("txt")}>
          {t.exportText}
        </button>
        <button type="button" onClick={() => props.onExport("csv")}>
          {t.exportCsv}
        </button>
        <button type="button" onClick={props.onShowHistory}>
          {t.showHistory}
        </button>
        {run.undoable > 0 && (
          <button type="button" onClick={props.onUndo}>
            {t.undo}
          </button>
        )}
        <button type="button" className="primary" onClick={props.onClose}>
          {t.done}
        </button>
      </footer>
    </>
  );
}
