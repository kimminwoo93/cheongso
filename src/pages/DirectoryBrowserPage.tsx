// SCR-07 디렉터리 내용 보기. 읽기 전용. docs/wireframes/SCR-07-directory-browser.md

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import * as api from "../api";
import type { DirectoryView, Entry, Listing } from "../api";
import { compareNames, formatBytes, formatCount, formatDate } from "../format";
import { describeError, getLanguage, strings } from "../i18n";
import { plainText } from "../plainText";

const t = strings.browser;

type SortKey = "name" | "size" | "modified";
type Sort = { key: SortKey; descending: boolean };

/** 가상 스크롤의 행 높이(px). styles.css의 .browser-row와 맞춘다. */
const ROW_HEIGHT = 32;
/** 화면 밖에 미리 그려 두는 행 수. */
const OVERSCAN = 10;

function compare(a: Entry, b: Entry, sort: Sort): number {
  // 폴더는 정렬 방향과 무관하게 항상 먼저 나온다. (FR-0007-02)
  if (a.isFolder !== b.isFolder) return a.isFolder ? -1 : 1;
  let order = 0;
  if (sort.key === "size") order = (a.size ?? 0) - (b.size ?? 0);
  if (sort.key === "modified")
    order = (a.modifiedMs ?? 0) - (b.modifiedMs ?? 0);
  if (order === 0) order = compareNames(a.name, b.name);
  return sort.descending ? -order : order;
}

function kindOf(entry: Entry): string {
  if (entry.excluded !== null) return t.excluded[entry.excluded];
  if (entry.isFolder) return t.folder;
  return entry.category ?? entry.extension?.toUpperCase() ?? t.other;
}

/** 정리 대상이 되는 파일만으로 만든 요약. (FR-0007-09) */
function summarize(entries: Entry[]) {
  const files = entries.filter((e) => !e.isFolder && e.excluded === null);
  const counts = new Map<string, number>();
  for (const file of files) {
    const key = file.category ?? t.other;
    counts.set(key, (counts.get(key) ?? 0) + 1);
  }
  return {
    files: files.length,
    bytes: files.reduce((sum, file) => sum + (file.size ?? 0), 0),
    categories: [...counts].sort(
      ([a, x], [b, y]) =>
        Number(a === t.other) - Number(b === t.other) || y - x,
    ),
  };
}

type Props = {
  directory: DirectoryView;
  onBack: () => void;
};

type State =
  | { status: "loading" }
  | { status: "ready"; listing: Listing }
  | { status: "error"; message: string };

export function DirectoryBrowserPage({ directory, onBack }: Props) {
  const [location, setLocation] = useState<string[]>([]);
  const [state, setState] = useState<State>({ status: "loading" });
  const [sort, setSort] = useState<Sort>({ key: "name", descending: false });
  const [filter, setFilter] = useState("");
  const [showExcluded, setShowExcluded] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);
  // 늦게 도착한 이전 요청의 결과가 화면을 덮어쓰지 않게 한다.
  const request = useRef(0);

  const load = useCallback(
    (target: string[]) => {
      const current = ++request.current;
      setLocation(target);
      setFilter("");
      setActionError(null);
      setState({ status: "loading" });
      api
        .browse(directory.id, target)
        .then((listing) => {
          if (current === request.current)
            setState({ status: "ready", listing });
        })
        .catch((e: unknown) => {
          if (current === request.current)
            setState({ status: "error", message: describeError(e) });
        });
    },
    [directory.id],
  );

  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect -- 마운트 시 최초 로드
    load([]);
  }, [load]);

  const entries = state.status === "ready" ? state.listing.entries : null;
  const visible = useMemo(() => {
    if (entries === null) return [];
    const needle = filter.trim().toLocaleLowerCase();
    return entries
      .filter((entry) => showExcluded || entry.excluded === null)
      .filter(
        (entry) =>
          needle === "" || entry.name.toLocaleLowerCase().includes(needle),
      )
      .sort((a, b) => compare(a, b, sort));
  }, [entries, filter, showExcluded, sort]);
  // 요약에는 범주 밖 파일을 묶는 이름("기타")이 들어 있어 언어가 바뀌면 다시 만든다.
  const language = getLanguage();
  const summary = useMemo(
    () => summarize(entries ?? []),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [entries, language],
  );

  function toggleSort(key: SortKey) {
    setSort((current) =>
      current.key === key
        ? { key, descending: !current.descending }
        : // 크기와 수정한 날은 큰 것·최근 것부터 보는 일이 많다.
          { key, descending: key !== "name" },
    );
  }

  function act(action: Promise<void>) {
    setActionError(null);
    action.catch((e: unknown) => setActionError(describeError(e)));
  }

  const sortLabel = (key: SortKey) =>
    `${t.columns[key]}${sort.key === key ? (sort.descending ? " ▼" : " ▲") : ""}`;
  const ariaSort = (key: SortKey) =>
    sort.key !== key ? "none" : sort.descending ? "descending" : "ascending";

  return (
    <section className="page browser">
      <header className="page-header">
        <h1>
          <button type="button" className="link" onClick={onBack}>
            ← {t.back}
          </button>{" "}
          {directory.alias}
        </h1>
        <div className="actions">
          <button
            type="button"
            onClick={() => act(api.revealEntry(directory.id, location))}
          >
            {t.reveal}
          </button>
          <button
            type="button"
            aria-label={t.refresh}
            title={t.refresh}
            onClick={() => load(location)}
          >
            ↻
          </button>
        </div>
      </header>

      <nav className="breadcrumb" aria-label={t.location}>
        {[directory.alias, ...location].map((part, index, parts) => {
          const target = location.slice(0, index);
          return index === parts.length - 1 ? (
            <span key={index} aria-current="location">
              {part}
            </span>
          ) : (
            <span key={index}>
              <button
                type="button"
                className="link"
                onClick={() => load(target)}
              >
                {part}
              </button>
              {" › "}
            </span>
          );
        })}
      </nav>

      {state.status === "ready" && (
        <p className="muted summary">
          <span>
            {t.summary(formatCount(summary.files), formatBytes(summary.bytes))}
          </span>
          <span>
            {summary.categories
              .map(([name, count]) => `${name} ${formatCount(count)}`)
              .join(" · ")}
          </span>
        </p>
      )}

      <div className="browser-tools">
        <input
          {...plainText}
          type="search"
          placeholder={t.filter}
          aria-label={t.filter}
          value={filter}
          onChange={(event) => setFilter(event.target.value)}
        />
        <label className="check">
          <input
            type="checkbox"
            checked={showExcluded}
            onChange={(event) => setShowExcluded(event.target.checked)}
          />
          {t.showExcluded}
        </label>
      </div>

      {actionError !== null && (
        <p className="banner error" role="alert">
          {actionError}
        </p>
      )}
      {state.status === "loading" && (
        <p className="muted">{strings.common.loading}</p>
      )}
      {state.status === "error" && (
        <p className="banner error" role="alert">
          {state.message}
        </p>
      )}

      {state.status === "ready" && (
        <div
          className="browser-table"
          role="table"
          aria-label={directory.alias}
        >
          <div className="browser-row browser-head" role="row">
            {(["name", "kind", "size", "modified"] as const).map((column) =>
              column === "kind" ? (
                <span key={column} role="columnheader">
                  {t.columns.kind}
                </span>
              ) : (
                <span
                  key={column}
                  role="columnheader"
                  aria-sort={ariaSort(column)}
                >
                  <button
                    type="button"
                    className="link"
                    onClick={() => toggleSort(column)}
                  >
                    {sortLabel(column)}
                  </button>
                </span>
              ),
            )}
            <span role="columnheader" />
          </div>
          {visible.length === 0 ? (
            <p className="muted empty-row">
              {entries?.length === 0 || (filter.trim() === "" && !showExcluded)
                ? t.empty
                : t.noMatch}
            </p>
          ) : (
            <VirtualRows
              // 폴더나 정렬이 바뀌면 스크롤을 맨 위로 되돌린다.
              key={`${location.join("/")}|${sort.key}|${sort.descending}`}
              entries={visible}
              onEnter={(entry) => load([...location, entry.name])}
              onOpen={(entry) =>
                act(api.openEntry(directory.id, [...location, entry.name]))
              }
              onReveal={(entry) =>
                act(api.revealEntry(directory.id, [...location, entry.name]))
              }
            />
          )}
        </div>
      )}
    </section>
  );
}

type RowsProps = {
  entries: Entry[];
  onEnter: (entry: Entry) => void;
  onOpen: (entry: Entry) => void;
  onReveal: (entry: Entry) => void;
};

/** 보이는 범위의 행만 그린다. 항목이 많은 폴더에서도 끊기지 않게 한다. (NFR-0007-01) */
function VirtualRows({ entries, onEnter, onOpen, onReveal }: RowsProps) {
  const [scrollTop, setScrollTop] = useState(0);
  const [height, setHeight] = useState(600);
  const container = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const element = container.current;
    if (element === null || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => {
      if (element.clientHeight > 0) setHeight(element.clientHeight);
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  const first = Math.max(0, Math.floor(scrollTop / ROW_HEIGHT) - OVERSCAN);
  const last = Math.min(
    entries.length,
    Math.ceil((scrollTop + height) / ROW_HEIGHT) + OVERSCAN,
  );

  return (
    <div
      ref={container}
      className="browser-body"
      role="rowgroup"
      onScroll={(event) => setScrollTop(event.currentTarget.scrollTop)}
    >
      <div
        style={{ height: entries.length * ROW_HEIGHT, position: "relative" }}
      >
        {entries.slice(first, last).map((entry, offset) => (
          <div
            key={entry.name}
            role="row"
            className={
              entry.excluded === null ? "browser-row" : "browser-row excluded"
            }
            style={{ position: "absolute", top: (first + offset) * ROW_HEIGHT }}
          >
            <span role="cell" className="name" title={entry.name}>
              {entry.isFolder ? (
                <button
                  type="button"
                  className="link"
                  onClick={() => onEnter(entry)}
                >
                  📁 {entry.name}
                </button>
              ) : (
                entry.name
              )}
            </span>
            <span role="cell">{kindOf(entry)}</span>
            <span role="cell" className="number">
              {entry.size === null ? "" : formatBytes(entry.size)}
            </span>
            <span role="cell">
              {entry.modifiedMs === null ? "" : formatDate(entry.modifiedMs)}
            </span>
            <span role="cell" className="row-actions">
              {!entry.isFolder && (
                <button
                  type="button"
                  className="link"
                  aria-label={`${entry.name} ${t.open}`}
                  onClick={() => onOpen(entry)}
                >
                  {t.open}
                </button>
              )}
              <button
                type="button"
                className="link"
                aria-label={`${entry.name} ${t.reveal}`}
                onClick={() => onReveal(entry)}
              >
                {t.reveal}
              </button>
            </span>
          </div>
        ))}
      </div>
    </div>
  );
}
