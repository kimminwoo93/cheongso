// 정리 흐름: 살펴보기 → 미리보기 → 실행 → 결과.
// docs/wireframes/SCR-03-plan-preview.md, SCR-04-run-progress-report.md

import { useEffect, useRef, useState } from "react";
import * as api from "../api";
import type {
  DirectoryPlan,
  DuplicateGroup,
  JournalEntry,
  Plan,
  PlanEdit,
  Progress,
  RunReport,
  UndoReport,
} from "../api";
import { isApiError } from "../api";
import { formatBytes, formatCount, formatDate } from "../format";
import { describeError, ko } from "../i18n/ko";

const t = ko.clean;

/** 한 번에 그리는 그룹 수. 더 보기로 늘린다. */
const GROUP_PAGE = 100;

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

/** 실행하면 제거될 파일. 포함된 디렉터리·그룹에서 남기지 않는 파일이다. */
function removals(plan: Plan) {
  return plan.directories
    .filter((directory) => directory.included && directory.skipped === null)
    .flatMap((directory) => directory.dedupe?.groups ?? [])
    .filter((group) => group.included)
    .flatMap((group) =>
      group.files.filter((f) => !group.keep.includes(f.path)),
    );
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
  const targets = removals(plan);
  const bytes = targets.reduce((sum, file) => sum + file.size, 0);
  const hasGroups = plan.directories.some(
    (directory) => (directory.dedupe?.groups.length ?? 0) > 0,
  );

  return (
    <>
      <header className="page-header">
        <h1>{t.planTitle}</h1>
        <span className="muted">
          {formatCount(targets.length)}건 · {formatBytes(bytes)}
        </span>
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
        {hasGroups && (
          <button
            type="button"
            className="primary"
            disabled={targets.length === 0}
            onClick={props.onExecute}
          >
            {t.execute(formatCount(targets.length))}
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
  const [shown, setShown] = useState(GROUP_PAGE);
  const { directoryId } = directory;
  const groups = directory.dedupe?.groups ?? [];
  const active = groups.filter((group) => group.included);
  const count = active.reduce(
    (sum, group) => sum + group.files.length - group.keep.length,
    0,
  );
  const bytes = active.reduce(
    (sum, group) => sum + group.size * (group.files.length - group.keep.length),
    0,
  );
  const removal = directory.dedupe?.removal;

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
        <span className="muted"> › {t.dedupeTitle}</span>
      </h2>
      {directory.skipped !== null && (
        <p className="muted">{t.skipDirectory[directory.skipped]}</p>
      )}
      {directory.skipped === null && groups.length === 0 && (
        <p className="muted">{t.nothing}</p>
      )}
      {directory.included && removal && groups.length > 0 && (
        <p className="muted">
          {removal.kind === "trash"
            ? `${t.toTrash(formatCount(count))} · ${t.reclaim(formatBytes(bytes))}`
            : t.toArchive(formatCount(count), removal.folder)}
        </p>
      )}
      {directory.included &&
        removal &&
        groups.slice(0, shown).map((group) => (
          <GroupCard
            key={group.id}
            group={group}
            root={directory.path}
            removalLabel={removal.kind === "trash" ? t.trash : t.archive}
            onInclude={(included) =>
              onEdit({
                kind: "group",
                directoryId,
                groupId: group.id,
                included,
              })
            }
            onKeep={(keep) =>
              onEdit({ kind: "keep", directoryId, groupId: group.id, keep })
            }
          />
        ))}
      {directory.included && groups.length > shown && (
        <button type="button" onClick={() => setShown(shown + GROUP_PAGE)}>
          {t.moreGroups(formatCount(groups.length - shown))}
        </button>
      )}
    </section>
  );
}

function GroupCard(props: {
  group: DuplicateGroup;
  root: string;
  removalLabel: string;
  onInclude: (included: boolean) => void;
  onKeep: (keep: string[]) => void;
}) {
  const { group } = props;
  const first =
    group.files.find((f) => group.keep.includes(f.path)) ?? group.files[0];
  /** 디렉터리 기준 상대 경로로 보여준다. */
  const relative = (path: string) =>
    path.startsWith(props.root) ? path.slice(props.root.length + 1) : path;

  return (
    <div className={group.included ? "group" : "group excluded"}>
      <label className="check group-title">
        <input
          type="checkbox"
          aria-label={t.groupLabel(first.name)}
          checked={group.included}
          onChange={(event) => props.onInclude(event.target.checked)}
        />
        {t.groupTitle(
          first.name,
          formatCount(group.files.length - 1),
          formatBytes(group.size),
        )}
      </label>
      <ul>
        {group.files.map((file) => {
          const kept = group.keep.includes(file.path);
          return (
            <li key={file.path} className={kept ? "kept" : "removed"}>
              <label className="check">
                <input
                  type="checkbox"
                  aria-label={t.keepLabel(relative(file.path))}
                  checked={kept}
                  // 마지막으로 남은 파일은 해제할 수 없다. (FR-0004-13)
                  disabled={
                    !group.included || (kept && group.keep.length === 1)
                  }
                  onChange={(event) =>
                    props.onKeep(
                      event.target.checked
                        ? [...group.keep, file.path]
                        : group.keep.filter((path) => path !== file.path),
                    )
                  }
                />
                <span className="tag">
                  {kept ? t.keep : props.removalLabel}
                </span>
              </label>
              <span className="name" title={file.path}>
                {relative(file.path)}
              </span>
              <span className="muted">{formatDate(file.modifiedMs)}</span>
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
