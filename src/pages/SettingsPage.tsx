// SCR-06 설정. docs/wireframes/SCR-06-settings.md

import { useEffect, useRef, useState } from "react";
import type { ChangeEvent, KeyboardEvent } from "react";
import * as api from "../api";
import type { Language, Settings } from "../api";
import { ConfirmDialog } from "../components/ConfirmDialog";
import { formatCount } from "../format";
import { describeError, LANGUAGES, setLanguage, strings } from "../i18n";

const t = strings.settings;

/** 코어가 받는 범위. src-tauri/crates/core/src/settings.rs */
const DAYS = { min: 1, max: 3650 };
const MIN_RUNS = { min: 0, max: 10000 };

type Range = { min: number; max: number };

/** 범위 안의 정수면 그 값, 아니면 null. */
function parse(text: string, range: Range): number | null {
  if (!/^\d+$/.test(text.trim())) return null;
  const value = Number(text);
  return value >= range.min && value <= range.max ? value : null;
}

type Props = {
  /** 사이드바에 보여주는 코어 버전. */
  coreVersion: string | null;
};

export function SettingsPage({ coreVersion }: Props) {
  /** 저장되어 있는 설정. 읽지 못했으면 null이고 고칠 수 없다. */
  const [saved, setSaved] = useState<Settings | null>(null);
  const [days, setDays] = useState("");
  const [minRuns, setMinRuns] = useState("");
  const [appVersion, setAppVersion] = useState<string | null>(null);
  /** 설정을 읽지 못한 이유. 다른 동작을 해도 지우지 않는다. */
  const [loadError, setLoadError] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [confirming, setConfirming] = useState(false);
  /**
   * 마지막으로 저장하라고 보낸 설정. 응답이 오기 전에 다른 항목을 저장해도 앞서 보낸
   * 값을 되돌리지 않도록, 저장할 때는 화면의 `saved`가 아니라 이것에 바꿀 항목만 얹는다.
   */
  const latest = useRef<Settings | null>(null);

  useEffect(() => {
    api
      .getSettings()
      .then((settings) => {
        latest.current = settings;
        setSaved(settings);
        setDays(String(settings.historyRetention.days));
        setMinRuns(String(settings.historyRetention.minRuns));
      })
      .catch((e: unknown) => setLoadError(describeError(e)));
    api
      .appVersion()
      .then(setAppVersion)
      .catch(() => setAppVersion(null));
  }, []);

  const parsedDays = parse(days, DAYS);
  const parsedMinRuns = parse(minRuns, MIN_RUNS);

  /**
   * 입력을 마치면(입력란을 떠나거나 Enter) 저장한다. 올바르지 않은 값은 저장하지 않는다.
   * 입력 중인 값(365를 치는 도중의 3)이 저장되어 이력이 지워지는 일을 막는다.
   */
  function commit() {
    if (saved === null || parsedDays === null || parsedMinRuns === null) return;
    const { days: oldDays, minRuns: oldMinRuns } = saved.historyRetention;
    if (parsedDays === oldDays && parsedMinRuns === oldMinRuns) return;
    save({ historyRetention: { days: parsedDays, minRuns: parsedMinRuns } });
  }

  /** 설정의 일부를 바꿔 저장한다. */
  function save(change: Partial<Settings>) {
    if (latest.current === null) return;
    const next = { ...latest.current, ...change };
    latest.current = next;
    setError(null);
    setNotice(null);
    api
      .saveSettings(next)
      .then((settings) => {
        // 그 사이 다른 저장을 보냈으면 그 응답이 화면을 정한다.
        if (latest.current !== next) return;
        latest.current = settings;
        setSaved(settings);
        // 저장된 뒤에 화면의 언어를 바꾼다. 저장하지 못한 언어로 보이지 않게 한다.
        setLanguage(settings.language);
        setNotice(t.saved);
      })
      .catch((e: unknown) => {
        if (latest.current === next) latest.current = saved;
        setError(describeError(e));
      });
  }

  // 입력란을 떠나지 않고 다른 화면으로 가도 고친 값을 저장한다.
  const pending = useRef(commit);
  useEffect(() => {
    pending.current = commit;
  });
  useEffect(() => () => pending.current(), []);

  const field = (value: string, set: (text: string) => void, range: Range) => ({
    type: "number",
    inputMode: "numeric" as const,
    min: range.min,
    max: range.max,
    value,
    disabled: saved === null,
    "aria-invalid": saved !== null && parse(value, range) === null,
    "aria-describedby": "retention-help",
    onChange: (event: ChangeEvent<HTMLInputElement>) => set(event.target.value),
    onBlur: commit,
    onKeyDown: (event: KeyboardEvent<HTMLInputElement>) => {
      if (event.key === "Enter") commit();
    },
  });

  /** 빠른 실행을 켜거나 끈다. 바로 저장한다. */
  function setQuickRun(quickRun: boolean) {
    // 입력 중인 보존 기간은 건드리지 않는다. 이 항목만 바꾼다.
    save({ quickRun });
  }

  /** 언어를 바꾼다. 바로 저장하고 적용한다. (FR-0008-03) */
  function chooseLanguage(language: Language) {
    save({ language });
  }

  /** 버튼 하나의 동작을 하고 결과를 알린다. */
  function act<T>(action: Promise<T>, done: (result: T) => string | null) {
    setError(null);
    setNotice(null);
    action
      .then((result) => setNotice(done(result)))
      .catch((e: unknown) => setError(describeError(e)));
  }

  return (
    <section className="page settings">
      <header className="page-header">
        <h1>{t.title}</h1>
      </header>
      {loadError !== null && (
        <p className="banner error" role="alert">
          {loadError} {t.loadFailed}
        </p>
      )}
      {error !== null && (
        <p className="banner error" role="alert">
          {error}
        </p>
      )}
      {notice !== null && (
        <p className="banner" role="status">
          {notice}
        </p>
      )}

      <section aria-label={t.languageTitle}>
        <h2>{t.languageTitle}</h2>
        <select
          aria-label={t.languageTitle}
          aria-describedby="language-help"
          value={saved?.language ?? ""}
          disabled={saved === null}
          onChange={(event) => chooseLanguage(event.target.value as Language)}
        >
          {saved === null && <option value="" />}
          {LANGUAGES.map((language) => (
            <option key={language.id} value={language.id} lang={language.id}>
              {language.name}
            </option>
          ))}
        </select>
        <p id="language-help" className="muted">
          {t.languageHint}
        </p>
      </section>

      <section aria-label={t.runTitle}>
        <h2>{t.runTitle}</h2>
        <label className="check">
          <input
            type="checkbox"
            checked={saved?.quickRun ?? false}
            disabled={saved === null}
            aria-describedby="quick-run-help"
            onChange={(event) => setQuickRun(event.target.checked)}
          />
          {t.quickRun}
        </label>
        <p id="quick-run-help" className="muted">
          {t.quickRunHint}
        </p>
      </section>

      <section aria-label={t.historyTitle}>
        <h2>{t.historyTitle}</h2>
        <p className="settings-row">
          <label>
            {t.retentionDays}
            <input {...field(days, setDays, DAYS)} />
            {t.days}
          </label>
          <label>
            {t.retentionMinRuns}
            <input {...field(minRuns, setMinRuns, MIN_RUNS)} />
            {t.runs}
          </label>
        </p>
        {saved !== null && (parsedDays === null || parsedMinRuns === null) ? (
          <p id="retention-help" className="field-error" role="status">
            {t.retentionRange(
              formatCount(DAYS.max),
              formatCount(MIN_RUNS.max),
              formatCount(saved.historyRetention.days),
              formatCount(saved.historyRetention.minRuns),
            )}
          </p>
        ) : (
          <p id="retention-help" className="muted">
            {t.retentionHint}
          </p>
        )}
        <button
          type="button"
          className="danger"
          onClick={() => setConfirming(true)}
        >
          {t.clearHistory}
        </button>
      </section>

      <section aria-label={t.dataTitle}>
        <h2>{t.dataTitle}</h2>
        <p className="muted">{t.dataHint}</p>
        <div className="actions">
          <button
            type="button"
            onClick={() => act(api.revealData(), () => null)}
          >
            {t.revealData}
          </button>
          <button
            type="button"
            onClick={() => act(api.clearHashCache(), () => t.cacheCleared)}
          >
            {t.clearCache}
          </button>
        </div>
        <p className="muted">{t.cacheHint}</p>
      </section>

      <section aria-label={t.aboutTitle}>
        <h2>{t.aboutTitle}</h2>
        <p>{t.versions(appVersion ?? "—", coreVersion ?? "—")}</p>
      </section>

      {confirming && (
        <ConfirmDialog
          title={t.clearHistoryTitle}
          confirmLabel={t.clearHistoryConfirm}
          danger
          onCancel={() => setConfirming(false)}
          onConfirm={() => {
            setConfirming(false);
            act(api.clearHistory(), (count) =>
              count === 0
                ? t.historyAlreadyEmpty
                : t.historyCleared(formatCount(count)),
            );
          }}
        >
          <p>{t.clearHistoryBody}</p>
        </ConfirmDialog>
      )}
    </section>
  );
}
