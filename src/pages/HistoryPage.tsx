// SCR-05 실행 이력 · 되돌리기. docs/wireframes/SCR-05-history.md

import { useCallback, useEffect, useState } from "react";
import * as api from "../api";
import type { JournalEntry, Run } from "../api";
import { ConfirmDialog } from "../components/ConfirmDialog";
import { formatBytes, formatCount, formatDateTime } from "../format";
import { describeError, ko } from "../i18n/ko";

const t = ko.history;

/** 한 번에 그리는 항목 수. */
const ENTRY_LIMIT = 500;

type Props = {
  /** 처음에 선택해 보여줄 실행. */
  initialRunId?: string | null;
};

function totals(run: Run) {
  return run.directories.reduce(
    (sum, d) => ({
      done: sum.done + d.summary.done,
      skipped: sum.skipped + d.summary.skipped,
      failed: sum.failed + d.summary.failed,
      reclaimedBytes: sum.reclaimedBytes + d.summary.reclaimedBytes,
    }),
    { done: 0, skipped: 0, failed: 0, reclaimedBytes: 0 },
  );
}

function badge(run: Run): string | null {
  if (run.finishedMs === null) return t.unfinishedBadge;
  if (run.undoneMs !== null)
    return run.undoable === 0 ? t.undoneBadge : t.partlyUndoneBadge;
  return run.cancelled ? t.stoppedBadge : null;
}

export function HistoryPage({ initialRunId = null }: Props) {
  const [runs, setRuns] = useState<Run[] | null>(null);
  const [selectedId, setSelectedId] = useState<string | null>(initialRunId);
  const [entries, setEntries] = useState<JournalEntry[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const [confirming, setConfirming] = useState(false);
  const [undoing, setUndoing] = useState(false);

  const select = useCallback((runId: string) => {
    setSelectedId(runId);
    setEntries(null);
    setMessage(null);
    api
      .historyEntries(runId)
      .then(setEntries)
      .catch((e: unknown) => setError(describeError(e)));
  }, []);

  useEffect(() => {
    api
      .listHistory()
      .then((list) => {
        setRuns(list);
        const first = list.find((run) => run.id === initialRunId) ?? list[0];
        if (first) select(first.id);
      })
      .catch((e: unknown) => {
        setRuns([]);
        setError(describeError(e));
      });
  }, [initialRunId, select]);

  const selected = runs?.find((run) => run.id === selectedId) ?? null;

  async function undo(run: Run) {
    setConfirming(false);
    setUndoing(true);
    setError(null);
    try {
      const report = await api.undoRun(run.id, null, () => {});
      setRuns((list) =>
        (list ?? []).map((r) => (r.id === run.id ? report.run : r)),
      );
      setEntries(await api.historyEntries(run.id));
      setMessage(
        ko.clean.undone(formatCount(report.restored)) +
          (report.problems.length > 0
            ? ` ${ko.clean.undoProblems(formatCount(report.problems.length))}`
            : ""),
      );
    } catch (e) {
      setError(describeError(e));
    } finally {
      setUndoing(false);
    }
  }

  // 폴더 생성은 파일 변경을 위한 준비라 목록에서 뺀다.
  const visible = (entries ?? []).filter((e) => e.action.kind !== "createDir");

  return (
    <section className="page split">
      <aside className="list-pane">
        <header className="page-header">
          <h1>{t.title}</h1>
        </header>
        {runs === null && <p className="muted">{ko.common.loading}</p>}
        {runs?.length === 0 && <p className="muted">{t.empty}</p>}
        <ul className="preset-list">
          {runs?.map((run) => (
            <li key={run.id}>
              <button
                type="button"
                className={run.id === selectedId ? "selected" : ""}
                aria-current={run.id === selectedId}
                onClick={() => select(run.id)}
              >
                {formatDateTime(run.startedMs)}
                {badge(run) !== null && (
                  <span className="badge">{badge(run)}</span>
                )}
                <br />
                <span className="muted">
                  {t.runSummary(
                    run.directories.map((d) => d.alias).join(", ") || "—",
                    formatCount(totals(run).done),
                  )}
                </span>
              </button>
            </li>
          ))}
        </ul>
      </aside>

      <div className="detail-pane">
        {error !== null && (
          <p className="banner error" role="alert">
            {error}
          </p>
        )}
        {message !== null && <p className="banner">{message}</p>}
        {selected === null && runs !== null && runs.length > 0 && (
          <p className="muted">{t.select}</p>
        )}
        {selected !== null && (
          <>
            <header className="page-header">
              <h2>{formatDateTime(selected.startedMs)}</h2>
              <button
                type="button"
                disabled={selected.undoable === 0 || undoing}
                onClick={() => setConfirming(true)}
              >
                {t.undoAll}
              </button>
            </header>
            <p>
              {ko.clean.resultSummary(
                formatCount(totals(selected).done),
                formatCount(totals(selected).skipped),
                formatCount(totals(selected).failed),
              )}
              {totals(selected).reclaimedBytes > 0 &&
                ` · ${ko.clean.reclaimed(formatBytes(totals(selected).reclaimedBytes))}`}
            </p>
            {entries === null && <p className="muted">{ko.common.loading}</p>}
            <ul className="problems">
              {visible.slice(0, ENTRY_LIMIT).map((entry) => (
                <EntryRow key={entry.seq} entry={entry} />
              ))}
            </ul>
            {visible.length > ENTRY_LIMIT && (
              <p className="muted">
                {t.moreEntries(formatCount(visible.length - ENTRY_LIMIT))}
              </p>
            )}
          </>
        )}
      </div>

      {confirming && selected !== null && (
        <ConfirmDialog
          title={t.undoTitle(formatCount(selected.undoable))}
          confirmLabel={ko.clean.undo}
          onCancel={() => setConfirming(false)}
          onConfirm={() => void undo(selected)}
        >
          {selected.trashed > 0 && (
            <p>{ko.clean.trashedHint(formatCount(selected.trashed))}</p>
          )}
        </ConfirmDialog>
      )}
    </section>
  );
}

function EntryRow({ entry }: { entry: JournalEntry }) {
  const { action, result } = entry;
  const text =
    action.kind === "move" ? `${action.from} → ${action.to}` : action.path;
  let status = "";
  if (entry.undone) status = t.undoneEntry;
  else if (result.status === "pending") status = t.pendingEntry;
  else if (result.status === "skipped")
    status = `${ko.clean.skippedLabel}: ${ko.clean.skipReason[result.reason]}`;
  else if (result.status === "failed")
    status = `${ko.clean.failedLabel}: ${result.detail}`;
  return (
    <li>
      <span className="tag">{t.actions[action.kind]}</span>
      <span className="name" title={text}>
        {text}
      </span>
      <span className="muted">{status}</span>
    </li>
  );
}
