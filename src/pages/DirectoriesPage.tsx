// SCR-01 디렉터리 리스트. docs/wireframes/SCR-01-directory-list.md

import { useCallback, useEffect, useRef, useState } from "react";
import * as api from "../api";
import type { DirectoryStats, DirectoryView, Preset } from "../api";
import { isApiError } from "../api";
import { ConfirmDialog } from "../components/ConfirmDialog";
import { formatBytes, formatCount, formatDateTime } from "../format";
import { describeError, strings } from "../i18n";
import { plainText } from "../plainText";

const t = strings.directories;

type StatsState = DirectoryStats | "loading" | "failed";

/** 정리를 실행할 수 있는 디렉터리: 읽을 수 있고 프리셋이 연결되어 있다. (FR-0006-01) */
const canClean = (directory: DirectoryView) =>
  directory.status === "ok" && directory.presetId !== null;

type Pending =
  | { kind: "overlap"; path: string; overlapping: string[] }
  | { kind: "remove"; directory: DirectoryView }
  | { kind: "quick"; directoryIds: string[] };

type Props = {
  /** 디렉터리의 내용 보기를 연다. (PRD-0007) */
  onOpen: (directory: DirectoryView) => void;
  /**
   * 이 디렉터리들의 정리를 시작한다(살펴보기 → 미리보기). (FR-0002-09/10)
   * `quick`이면 미리보기를 건너뛰고 바로 실행한다. (FR-0006-14)
   */
  onClean: (directoryIds: string[], quick?: boolean) => void;
  onShowRun: (runId: string) => void;
};

export function DirectoriesPage({ onOpen, onClean, onShowRun }: Props) {
  const [directories, setDirectories] = useState<DirectoryView[] | null>(null);
  const [presets, setPresets] = useState<Preset[]>([]);
  const [suggestions, setSuggestions] = useState<string[]>([]);
  const [stats, setStats] = useState<Record<string, StatsState>>({});
  const [error, setError] = useState<string | null>(null);
  const [pending, setPending] = useState<Pending | null>(null);
  const [renamingId, setRenamingId] = useState<string | null>(null);
  const [checked, setChecked] = useState<string[]>([]);
  /** 설정에서 빠른 실행을 켰는가. 읽지 못하면 꺼진 것으로 본다. (FR-0006-14) */
  const [quickRun, setQuickRun] = useState(false);

  useEffect(() => {
    api
      .getSettings()
      .then((settings) => setQuickRun(settings.quickRun))
      .catch(() => setQuickRun(false));
  }, []);

  const loadStats = useCallback((directory: DirectoryView) => {
    if (directory.status !== "ok") return;
    setStats((current) => ({ ...current, [directory.id]: "loading" }));
    api
      .directoryStats(directory.id)
      .then((result) =>
        setStats((current) => ({ ...current, [directory.id]: result })),
      )
      .catch(() =>
        setStats((current) => ({ ...current, [directory.id]: "failed" })),
      );
  }, []);

  /**
   * 목록을 다시 읽는다. 파일 수·용량 집계는 `statsFor`가 없으면 전체,
   * 디렉터리 ID면 그 하나만, 빈 문자열이면 다시 하지 않는다.
   */
  const reload = useCallback(
    async (statsFor?: string) => {
      try {
        const [list, suggested] = await Promise.all([
          api.listDirectories(),
          api.suggestDirectories(),
        ]);
        setDirectories(list);
        setSuggestions(suggested);
        list
          .filter((d) => statsFor === undefined || d.id === statsFor)
          .forEach(loadStats);
      } catch (e) {
        setDirectories((current) => current ?? []);
        setError(describeError(e));
      }
    },
    [loadStats],
  );

  const add = useCallback(
    async (path: string, allowOverlap = false) => {
      setError(null);
      try {
        const added = await api.addDirectory(path, allowOverlap);
        await reload(added.id);
      } catch (e) {
        if (isApiError(e) && e.code === "overlaps") {
          setPending({ kind: "overlap", path, overlapping: e.paths });
        } else {
          setError(`${path} — ${describeError(e)}`);
        }
      }
    },
    [reload],
  );

  // 끌어다 놓기 구독은 한 번만 하고, 최신 add를 ref로 부른다.
  const addRef = useRef(add);
  useEffect(() => {
    addRef.current = add;
  }, [add]);

  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect -- 마운트 시 최초 로드
    void reload();
    api
      .listPresets()
      .then(setPresets)
      .catch((e: unknown) => setError(describeError(e)));
    return api.onPathsDropped(async (paths) => {
      for (const path of paths) await addRef.current(path);
    });
  }, [reload]);

  async function pickAndAdd() {
    try {
      const path = await api.pickDirectory();
      if (path !== null) await add(path);
    } catch (e) {
      setError(describeError(e));
    }
  }

  async function update(
    directory: DirectoryView,
    change: Partial<api.DirectoryEdit>,
  ) {
    setError(null);
    try {
      await api.updateDirectory(directory.id, {
        alias: directory.alias,
        presetId: directory.presetId,
        includeSubdirs: directory.includeSubdirs,
        ...change,
      });
      await reload("includeSubdirs" in change ? directory.id : "");
    } catch (e) {
      setError(describeError(e));
    }
  }

  async function run(action: () => Promise<unknown>) {
    setError(null);
    try {
      await action();
    } catch (e) {
      setError(describeError(e));
    }
  }

  const cleanable = (directories ?? []).filter(canClean);
  // 선택한 뒤 프리셋을 떼거나 경로가 사라진 디렉터리는 넘기지 않는다. 순서는 리스트 순서다.
  const selected = cleanable.filter((d) => checked.includes(d.id));

  // 빠른 실행은 고른 것이 있으면 그것만, 없으면 실행할 수 있는 전부를 대상으로 한다.
  const quickTargets = selected.length > 0 ? selected : cleanable;

  return (
    <section className="page">
      <header className="page-header">
        <h1>{t.title}</h1>
        <button type="button" className="primary" onClick={pickAndAdd}>
          + {t.add}
        </button>
        {selected.length > 0 && (
          <button
            type="button"
            onClick={() => onClean(selected.map((d) => d.id))}
          >
            {t.cleanSelected(formatCount(selected.length))}
          </button>
        )}
        <button
          type="button"
          disabled={cleanable.length === 0}
          onClick={() => onClean(cleanable.map((d) => d.id))}
        >
          {t.cleanAll}
        </button>
        {quickRun && quickTargets.length > 0 && (
          <button
            type="button"
            onClick={() =>
              setPending({
                kind: "quick",
                directoryIds: quickTargets.map((d) => d.id),
              })
            }
          >
            {t.quickRun(formatCount(quickTargets.length))}
          </button>
        )}
      </header>

      {error !== null && (
        <p className="banner error" role="alert">
          {error}
        </p>
      )}

      {directories === null && (
        <p className="muted">{strings.common.loading}</p>
      )}

      {directories !== null && directories.length === 0 && (
        <div className="empty">
          <p>{t.empty}</p>
          <p className="muted">{t.emptyHint}</p>
        </div>
      )}

      {directories !== null && directories.length > 0 && (
        <ul className="card-list">
          {directories.map((directory) => (
            <DirectoryRow
              key={directory.id}
              directory={directory}
              presets={presets}
              stats={stats[directory.id]}
              renaming={renamingId === directory.id}
              onStartRename={() => setRenamingId(directory.id)}
              onRename={(alias) => {
                setRenamingId(null);
                if (alias !== null && alias !== directory.alias)
                  void update(directory, { alias });
              }}
              onUpdate={(change) => void update(directory, change)}
              checked={selected.includes(directory)}
              onCheck={(on) =>
                setChecked((current) =>
                  on
                    ? [...current, directory.id]
                    : current.filter((id) => id !== directory.id),
                )
              }
              onOpen={() => onOpen(directory)}
              onClean={() => onClean([directory.id])}
              onShowRun={onShowRun}
              onReveal={() => void run(() => api.revealDirectory(directory.id))}
              onRemove={() => setPending({ kind: "remove", directory })}
            />
          ))}
        </ul>
      )}

      {directories !== null && suggestions.length > 0 && (
        <div className="suggestions">
          <span className="muted">{t.suggestions}</span>
          {suggestions.map((path) => (
            <button key={path} type="button" onClick={() => void add(path)}>
              + {path}
            </button>
          ))}
        </div>
      )}

      {pending?.kind === "quick" && (
        <ConfirmDialog
          title={t.quickRunTitle}
          confirmLabel={t.quickRunConfirm}
          onCancel={() => setPending(null)}
          onConfirm={() => {
            const { directoryIds } = pending;
            setPending(null);
            onClean(directoryIds, true);
          }}
        >
          <p>{t.quickRunBody(formatCount(pending.directoryIds.length))}</p>
          <ul>
            {cleanable
              .filter((d) => pending.directoryIds.includes(d.id))
              .map((d) => (
                <li key={d.id}>{d.alias}</li>
              ))}
          </ul>
        </ConfirmDialog>
      )}

      {pending?.kind === "overlap" && (
        <ConfirmDialog
          title={t.overlapTitle}
          confirmLabel={t.addAnyway}
          onCancel={() => setPending(null)}
          onConfirm={() => {
            setPending(null);
            void add(pending.path, true);
          }}
        >
          <p>{t.overlapBody}</p>
          <ul>
            {pending.overlapping.map((path) => (
              <li key={path}>
                <code>{path}</code>
              </li>
            ))}
          </ul>
        </ConfirmDialog>
      )}

      {pending?.kind === "remove" && (
        <ConfirmDialog
          title={t.removeTitle(pending.directory.alias)}
          confirmLabel={t.remove}
          danger
          onCancel={() => setPending(null)}
          onConfirm={() => {
            const { id } = pending.directory;
            setPending(null);
            void run(async () => {
              await api.removeDirectory(id);
              await reload("");
            });
          }}
        >
          <p>{t.removeBody}</p>
        </ConfirmDialog>
      )}
    </section>
  );
}

type RowProps = {
  directory: DirectoryView;
  presets: Preset[];
  stats: StatsState | undefined;
  renaming: boolean;
  /** 일괄 정리 대상으로 골랐는가. */
  checked: boolean;
  onCheck: (checked: boolean) => void;
  onStartRename: () => void;
  /** null이면 취소. */
  onRename: (alias: string | null) => void;
  onUpdate: (change: Partial<api.DirectoryEdit>) => void;
  onOpen: () => void;
  onClean: () => void;
  onShowRun: (runId: string) => void;
  onReveal: () => void;
  onRemove: () => void;
};

function DirectoryRow({
  directory,
  presets,
  stats,
  renaming,
  checked,
  onCheck,
  onStartRename,
  onRename,
  onUpdate,
  onOpen,
  onClean,
  onShowRun,
  onReveal,
  onRemove,
}: RowProps) {
  const unavailable = directory.status !== "ok";
  return (
    <li className={unavailable ? "card unavailable" : "card"}>
      <input
        type="checkbox"
        className="card-check"
        aria-label={t.select(directory.alias)}
        checked={checked}
        disabled={!canClean(directory)}
        onChange={(event) => onCheck(event.target.checked)}
      />
      <div className="card-main">
        <div className="card-title">
          {renaming ? (
            <form
              onSubmit={(event) => {
                event.preventDefault();
                const input = event.currentTarget.elements.namedItem("alias");
                onRename((input as HTMLInputElement).value.trim() || null);
              }}
            >
              <input
                {...plainText}
                name="alias"
                aria-label={t.aliasLabel}
                defaultValue={directory.alias}
                autoFocus
                onBlur={() => onRename(null)}
                onKeyDown={(event) => {
                  if (event.key === "Escape") onRename(null);
                }}
              />
            </form>
          ) : unavailable ? (
            <strong>{directory.alias}</strong>
          ) : (
            <button
              type="button"
              className="link title-link"
              title={strings.browser.openDirectory(directory.alias)}
              onClick={onOpen}
            >
              {directory.alias}
            </button>
          )}
          {unavailable && (
            <span className="badge warning">
              {strings.status[directory.status]}
            </span>
          )}
        </div>
        <code className="path" title={directory.path}>
          {directory.path}
        </code>
        <div className="card-meta">
          <label>
            {t.preset}{" "}
            <select
              value={directory.presetId ?? ""}
              onChange={(event) =>
                onUpdate({ presetId: event.target.value || null })
              }
            >
              <option value="">{t.noPreset}</option>
              {presets.map((preset) => (
                <option key={preset.id} value={preset.id}>
                  {preset.name}
                </option>
              ))}
            </select>
          </label>
          {!unavailable && (
            <span className="muted">
              {stats === undefined || stats === "loading"
                ? t.counting
                : stats === "failed"
                  ? "—"
                  : t.stats(formatCount(stats.files), formatBytes(stats.bytes))}
              {directory.includeSubdirs && ` · ${t.includeSubdirs}`}
            </span>
          )}
        </div>
        {!unavailable &&
          (directory.lastRun === null ? (
            <span className="muted">{strings.clean.lastRunNone}</span>
          ) : (
            <button
              type="button"
              className="link last-run"
              onClick={() => onShowRun(directory.lastRun!.runId)}
            >
              {strings.clean.lastRun(
                formatDateTime(directory.lastRun.finishedMs),
                formatCount(directory.lastRun.summary.done),
              )}
              {directory.lastRun.summary.reclaimedBytes > 0 &&
                ` · ${strings.clean.reclaimed(formatBytes(directory.lastRun.summary.reclaimedBytes))}`}
              {directory.lastRun.undone !== "no" &&
                ` · ${strings.clean.lastRunUndone[directory.lastRun.undone]}`}
            </button>
          ))}
      </div>
      {!unavailable && (
        <button
          type="button"
          className="primary clean"
          disabled={directory.presetId === null}
          title={
            directory.presetId === null ? strings.clean.needsPreset : undefined
          }
          aria-label={`${directory.alias} ${strings.clean.run}`}
          onClick={onClean}
        >
          {strings.clean.run}
        </button>
      )}
      <details className="menu">
        <summary aria-label={`${directory.alias} ${t.menu}`}>⋯</summary>
        <div className="menu-items">
          <button type="button" onClick={onStartRename}>
            {t.rename}
          </button>
          <label>
            <input
              type="checkbox"
              checked={directory.includeSubdirs}
              onChange={(event) =>
                onUpdate({ includeSubdirs: event.target.checked })
              }
            />
            {t.includeSubdirs}
          </label>
          <button type="button" onClick={onReveal} disabled={unavailable}>
            {t.reveal}
          </button>
          <button type="button" className="danger-text" onClick={onRemove}>
            {t.remove}
          </button>
        </div>
      </details>
    </li>
  );
}
