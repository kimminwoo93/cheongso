// 정리 흐름: 살펴보기 → 미리보기 → 실행 → 결과.
// docs/wireframes/SCR-03-plan-preview.md, SCR-04-run-progress-report.md

import { useEffect, useRef, useState } from "react";
import * as api from "../api";
import type {
  ClassifyMove,
  ClassifyPlan,
  DirectoryPlan,
  DuplicateGroup,
  JournalEntry,
  Plan,
  PlanEdit,
  Progress,
  Removal,
  RunReport,
  Task,
  UndoReport,
  VersionGroup,
} from "../api";
import { isApiError } from "../api";
import {
  formatBytes,
  formatCount,
  formatDate,
  formatDateTime,
} from "../format";
import { describeError, ko } from "../i18n/ko";

const t = ko.clean;

/** 한 번에 그리는 그룹 수. 더 보기로 늘린다. */
const GROUP_PAGE = 100;

/** 한 번에 그리는 분류 항목 수. */
const FILE_PAGE = 300;

type Stage =
  | {
      name: "working";
      kind: "scan" | "run" | "undo";
      progress: Progress | null;
    }
  | { name: "preview"; plan: Plan }
  | { name: "result"; report: RunReport; undo: UndoReport | null };

type Props = {
  directoryIds: string[];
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
  const kept = group.files.filter((f) => group.keep.includes(f.path));
  if (group.included && kept.length === 1 && kept[0].strippedName !== null) {
    notes.push(t.renameHint(kept[0].name, kept[0].strippedName));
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
    });
  }
  return views;
}

/** 그룹에서 제거될 파일. */
const removedRows = (group: GroupView) =>
  group.rows.filter((row) => !group.keep.includes(row.path));

/** 실행할 분류 항목. 건너뛰기로 정해진 충돌은 포함 여부와 무관하게 실행하지 않는다. */
const isUnmovable = (move: ClassifyMove) =>
  move.conflict === "skipped" || move.conflict === "blocked";

const isActiveMove = (move: ClassifyMove) =>
  move.included && !isUnmovable(move);

/** 실행하면 수행할 변경의 수: 치울 파일과 옮길 파일. */
function countChanges(plan: Plan) {
  return plan.directories
    .filter((directory) => directory.included && directory.skipped === null)
    .reduce((sum, directory) => {
      const removed = taskViews(directory)
        .flatMap((view) => view.groups)
        .filter((group) => group.included)
        .flatMap(removedRows).length;
      const moved = directory.classify?.moves.filter(isActiveMove).length ?? 0;
      return sum + removed + moved;
    }, 0);
}

export function CleanupFlow({ directoryIds, onClose, onShowHistory }: Props) {
  const [stage, setStage] = useState<Stage>({
    name: "working",
    kind: "scan",
    progress: null,
  });
  const [error, setError] = useState<string | null>(null);
  const [cancelling, setCancelling] = useState(false);
  const started = useRef(false);

  const onProgress = (kind: "scan" | "run" | "undo") => (progress: Progress) =>
    setStage((current) =>
      current.name === "working"
        ? { name: "working", kind, progress }
        : current,
    );

  useEffect(() => {
    // 개발 모드의 이중 마운트에서 스캔을 두 번 시작하지 않는다.
    if (started.current) return;
    started.current = true;
    api
      .createPlan(directoryIds, onProgress("scan"))
      .then((plan) => setStage({ name: "preview", plan }))
      .catch((e: unknown) => {
        if (isApiError(e) && e.code === "cancelled") onClose();
        else setError(describeError(e));
      });
    // eslint-disable-next-line react-hooks/exhaustive-deps -- 마운트 시 한 번만 스캔한다
  }, []);

  function cancel() {
    setCancelling(true);
    api.cancelJob().catch((e: unknown) => setError(describeError(e)));
  }

  async function edit(plan: Plan, change: PlanEdit) {
    setError(null);
    try {
      setStage({
        name: "preview",
        plan: await api.updatePlan(plan.id, change),
      });
    } catch (e) {
      setError(describeError(e));
    }
  }

  async function execute(plan: Plan) {
    setError(null);
    setCancelling(false);
    setStage({ name: "working", kind: "run", progress: null });
    try {
      const report = await api.executePlan(plan.id, onProgress("run"));
      setStage({ name: "result", report, undo: null });
    } catch (e) {
      // 시작하지 못했으면 미리보기로 돌아가 다시 시도하거나 닫을 수 있게 한다.
      setError(describeError(e));
      setStage({ name: "preview", plan });
    }
  }

  async function undo(report: RunReport) {
    setError(null);
    setCancelling(false);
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

  function close(plan?: Plan) {
    if (plan) api.discardPlan(plan.id).catch(() => {});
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
        <Preview
          plan={stage.plan}
          onEdit={(change) => void edit(stage.plan, change)}
          onClose={() => close(stage.plan)}
          onExecute={() => void execute(stage.plan)}
        />
      )}
      {stage.name === "result" && (
        <Result
          report={stage.report}
          undo={stage.undo}
          onUndo={() => void undo(stage.report)}
          onShowHistory={() => onShowHistory(stage.report.run.id)}
          onClose={() => close()}
        />
      )}
    </section>
  );
}

function Working(props: {
  kind: "scan" | "run" | "undo";
  progress: Progress | null;
  cancelling: boolean;
  onCancel: () => void;
}) {
  const { kind, progress } = props;
  const title = { scan: t.scanning, run: t.running, undo: t.undoing }[kind];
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
        {[progress?.directory, progress?.current].filter(Boolean).join(" › ")}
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
  onEdit: (edit: PlanEdit) => void;
  onClose: () => void;
  onExecute: () => void;
}) {
  const { plan } = props;
  const count = countChanges(plan);
  const hasChanges = plan.directories.some(
    (directory) =>
      taskViews(directory).some((view) => view.groups.length > 0) ||
      (directory.classify?.moves.length ?? 0) > 0,
  );

  return (
    <>
      <header className="page-header">
        <h1>{t.planTitle}</h1>
        <span className="muted">{formatCount(count)}건</span>
      </header>
      <div className="flow-body">
        {plan.directories.map((directory) => (
          <DirectorySection
            key={directory.directoryId}
            directory={directory}
            // 디렉터리가 하나뿐이면 디렉터리 단위 제외는 닫기와 같으므로 숨긴다.
            selectable={plan.directories.length > 1}
            onEdit={props.onEdit}
          />
        ))}
      </div>
      <footer className="flow-footer">
        <button type="button" onClick={props.onClose}>
          {t.close}
        </button>
        {hasChanges && (
          <button
            type="button"
            className="primary"
            disabled={count === 0}
            onClick={props.onExecute}
          >
            {t.execute(formatCount(count))}
          </button>
        )}
      </footer>
    </>
  );
}

function DirectorySection(props: {
  directory: DirectoryPlan;
  selectable: boolean;
  onEdit: (edit: PlanEdit) => void;
}) {
  const { directory, onEdit } = props;
  const { directoryId } = directory;

  return (
    <section className="plan-directory">
      <h2>
        {props.selectable && directory.skipped === null ? (
          <label className="check">
            <input
              type="checkbox"
              aria-label={t.includeDirectory(directory.alias)}
              checked={directory.included}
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
      </h2>
      {directory.skipped !== null && (
        <p className="muted">{t.skipDirectory[directory.skipped]}</p>
      )}
      {taskViews(directory).map((view) => (
        <TaskSection
          key={view.task}
          view={view}
          active={directory.included}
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
      {directory.classify && (
        <ClassifySection
          plan={directory.classify}
          active={directory.included}
          onEdit={(edit) => onEdit({ ...edit, directoryId })}
        />
      )}
    </section>
  );
}

type ClassifyEdit =
  | { kind: "move"; moveId: string; included: boolean }
  | { kind: "target"; moveId: string; folder: string };

function ClassifySection(props: {
  plan: ClassifyPlan;
  active: boolean;
  onEdit: (edit: ClassifyEdit) => void;
}) {
  const { plan } = props;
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
      <h3>{t.classifyTitle}</h3>
      {plan.moves.length + plan.unmatchedCount + plan.recentCount === 0 ? (
        <p className="muted">{t.nothingClassify}</p>
      ) : (
        <p className="muted">{summary.join(" · ")}</p>
      )}
      {props.active &&
        [...folders.entries()]
          .sort(([a], [b]) => a.localeCompare(b, "ko"))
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
      {props.active && plan.moves.length > shown && (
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
          disabled={isUnmovable(move)}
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
      {folder === null ? (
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
    </li>
  );
}

function TaskSection(props: {
  view: TaskView;
  /** 디렉터리가 실행에 포함되어 있는가. */
  active: boolean;
  onInclude: (groupId: string, included: boolean) => void;
  onKeep: (groupId: string, keep: string[]) => void;
}) {
  const { view } = props;
  const [shown, setShown] = useState(GROUP_PAGE);
  const removed = view.groups.filter((g) => g.included).flatMap(removedRows);
  const bytes = removed.reduce((sum, row) => sum + row.size, 0);
  const review = view.groups.filter((group) => group.warning !== null).length;

  return (
    <section className="plan-task" aria-label={view.title}>
      <h3>
        {view.title}
        {review > 0 && (
          <span className="badge warning">
            {t.needsReview} {formatCount(review)}
          </span>
        )}
      </h3>
      {view.groups.length === 0 && <p className="muted">{view.empty}</p>}
      {props.active && view.groups.length > 0 && (
        <p className="muted">
          {view.removal.kind === "trash"
            ? `${t.toTrash(formatCount(removed.length))} · ${t.reclaim(formatBytes(bytes))}`
            : t.toArchive(formatCount(removed.length), view.removal.folder)}
        </p>
      )}
      {props.active &&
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
      {props.active && view.groups.length > shown && (
        <button type="button" onClick={() => setShown(shown + GROUP_PAGE)}>
          {t.moreGroups(formatCount(view.groups.length - shown))}
        </button>
      )}
    </section>
  );
}

function GroupCard(props: {
  group: GroupView;
  removalLabel: string;
  onInclude: (included: boolean) => void;
  onKeep: (keep: string[]) => void;
}) {
  const { group } = props;

  return (
    <div className={group.included ? "group" : "group excluded"}>
      <label className="check group-title">
        <input
          type="checkbox"
          aria-label={group.label}
          checked={group.included}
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
                    !group.included || (kept && group.keep.length === 1)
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
                  {kept ? t.keep : props.removalLabel}
                </span>
              </label>
              <span className="name" title={row.path}>
                {row.name}
                {!kept && row.target !== null && (
                  <span className="target"> → {row.target}</span>
                )}
              </span>
              <span className="muted">{row.detail}</span>
            </li>
          );
        })}
      </ul>
    </div>
  );
}

function describeProblem(entry: JournalEntry): [string, string] {
  if (entry.result.status === "skipped")
    return [t.skippedLabel, t.skipReason[entry.result.reason]];
  if (entry.result.status === "failed")
    return [t.failedLabel, entry.result.detail];
  return ["", ""];
}

function Result(props: {
  report: RunReport;
  undo: UndoReport | null;
  onUndo: () => void;
  onShowHistory: () => void;
  onClose: () => void;
}) {
  const { run, problems } = props.report;
  const total = run.directories.reduce(
    (sum, d) => ({
      done: sum.done + d.summary.done,
      skipped: sum.skipped + d.summary.skipped,
      failed: sum.failed + d.summary.failed,
      reclaimedBytes: sum.reclaimedBytes + d.summary.reclaimedBytes,
    }),
    { done: 0, skipped: 0, failed: 0, reclaimedBytes: 0 },
  );
  const pathOf = (entry: JournalEntry) =>
    entry.action.kind === "move" ? entry.action.from : entry.action.path;

  return (
    <>
      <header className="page-header">
        <h1>{run.cancelled ? t.stopped : t.finished}</h1>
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
        {problems.length > 0 && (
          <details open>
            <summary>{t.problems(formatCount(problems.length))}</summary>
            <ul className="problems">
              {problems.map((entry) => {
                const [label, reason] = describeProblem(entry);
                return (
                  <li key={entry.seq}>
                    <span className="tag">{label}</span>
                    <span className="name" title={pathOf(entry)}>
                      {pathOf(entry)}
                    </span>
                    <span className="muted">{reason}</span>
                  </li>
                );
              })}
            </ul>
          </details>
        )}
      </div>
      <footer className="flow-footer">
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
