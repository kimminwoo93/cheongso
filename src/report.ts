// 실행 결과 리포트를 텍스트와 CSV로 만든다. (FR-0006-25)

import type { JournalEntry, Run, RunReport, RunSummary } from "./api";
import {
  formatBytes,
  formatCount,
  formatDateTime,
  formatDuration,
} from "./format";
import { strings } from "./i18n";

const t = strings.clean;

/** 작업 이름. 읽을 때의 언어로 나온다. */
export const taskTitle = {
  get dedupe() {
    return t.dedupeTitle;
  },
  get versions() {
    return t.versionsTitle;
  },
  get classify() {
    return t.classifyTitle;
  },
};

export function totals(run: Run): RunSummary {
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

/** 한 디렉터리(또는 전체)의 결과 한 줄. */
export function summaryLine(summary: RunSummary): string {
  return [
    t.directoryResult(formatCount(summary.done)),
    summary.skipped > 0 && t.skippedCount(formatCount(summary.skipped)),
    summary.failed > 0 && t.failedCount(formatCount(summary.failed)),
    summary.reclaimedBytes > 0 &&
      t.reclaimed(formatBytes(summary.reclaimedBytes)),
  ]
    .filter(Boolean)
    .join(" · ");
}

export function describeProblem(entry: JournalEntry): [string, string] {
  if (entry.result.status === "skipped")
    return [t.skippedLabel, t.skipReason[entry.result.reason]];
  if (entry.result.status === "failed")
    return [t.failedLabel, entry.result.detail];
  if (entry.result.status === "pending") return [t.report.pending, ""];
  return [t.report.done, ""];
}

export const sourceOf = (entry: JournalEntry) =>
  entry.action.kind === "move" ? entry.action.from : entry.action.path;

export function reportText({ run, problems, skipped }: RunReport): string {
  const lines = [
    run.cancelled ? t.stopped : t.finished,
    `${t.report.started}: ${formatDateTime(run.startedMs)}`,
  ];
  if (run.finishedMs !== null)
    lines.push(t.duration(formatDuration(run.finishedMs - run.startedMs)));
  if (run.cancelled) lines.push(t.report.cancelled);
  lines.push(summaryLine(totals(run)), "");

  for (const directory of run.directories) {
    lines.push(`${directory.alias} (${directory.path})`);
    lines.push(`  ${summaryLine(directory.summary)}`);
    for (const { task, summary } of directory.tasks)
      lines.push(`  - ${taskTitle[task]}: ${summaryLine(summary)}`);
  }
  if (skipped.length > 0) {
    lines.push("", t.report.skippedDirectories);
    for (const directory of skipped)
      lines.push(`  ${directory.alias} — ${t.skipDirectory[directory.reason]}`);
  }
  if (problems.length > 0) {
    lines.push("", t.report.problems);
    for (const entry of problems) {
      const [label, reason] = describeProblem(entry);
      lines.push(`  [${label}] ${sourceOf(entry)} — ${reason}`);
    }
  }
  return lines.join("\n") + "\n";
}

/** 스프레드시트가 수식으로 읽을 수 있는 값은 글자로 읽히게 한다. 전각 기호도 막는다. */
function cell(value: string | number): string {
  let text = String(value);
  if (typeof value === "string" && /^[=+\-@\t\r＝＋－＠]/.test(text))
    text = `'${text}`;
  return /[",\n\r]/.test(text) ? `"${text.replace(/"/g, '""')}"` : text;
}

/** 수행한 변경 전부를 한 줄씩. 폴더 생성은 뺀다. */
export function reportCsv(run: Run, entries: JournalEntry[]): string {
  const alias = new Map(run.directories.map((d) => [d.directoryId, d.alias]));
  const rows: (string | number)[][] = [[...t.report.columns]];
  for (const entry of entries) {
    if (entry.action.kind === "createDir") continue;
    const [label, reason] = describeProblem(entry);
    rows.push([
      alias.get(entry.directoryId) ?? entry.directoryId,
      taskTitle[entry.task],
      strings.history.actions[entry.action.kind],
      label,
      reason,
      sourceOf(entry),
      entry.action.kind === "move" ? entry.action.to : "",
      entry.bytes,
    ]);
  }
  // 엑셀이 한글을 깨뜨리지 않도록 BOM을 붙인다.
  return (
    "\uFEFF" + rows.map((row) => row.map(cell).join(",")).join("\r\n") + "\r\n"
  );
}

/** `청소-리포트-20261204-1530.txt` 같은 파일 이름. 언어를 따른다. (FR-0008-05) */
export function reportFileName(run: Run, extension: "txt" | "csv"): string {
  const at = new Date(run.startedMs);
  const pad = (value: number) => String(value).padStart(2, "0");
  const stamp =
    `${at.getFullYear()}${pad(at.getMonth() + 1)}${pad(at.getDate())}` +
    `-${pad(at.getHours())}${pad(at.getMinutes())}`;
  return `${t.reportName}-${stamp}.${extension}`;
}
