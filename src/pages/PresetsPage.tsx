// SCR-02 프리셋 목록 · 편집. docs/wireframes/SCR-02-presets.md

import { useCallback, useEffect, useState } from "react";
import * as api from "../api";
import type { DirectoryView, Preset, PresetDefaults } from "../api";
import { ConfirmDialog } from "../components/ConfirmDialog";
import { describeError, ko } from "../i18n/ko";
import { PresetForm } from "./PresetForm";

const t = ko.presets;

type Pending =
  { kind: "discard"; then: () => void } | { kind: "delete"; preset: Preset };

type Props = {
  /** 저장하지 않은 변경이 있는지 알린다. 화면을 떠나기 전 확인에 쓴다. */
  onDirtyChange?: (dirty: boolean) => void;
};

export function PresetsPage({ onDirtyChange }: Props) {
  const [presets, setPresets] = useState<Preset[] | null>(null);
  const [directories, setDirectories] = useState<DirectoryView[]>([]);
  const [defaults, setDefaults] = useState<PresetDefaults | null>(null);
  const [draft, setDraft] = useState<Preset | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [pending, setPending] = useState<Pending | null>(null);

  const saved = presets?.find((p) => p.id === draft?.id) ?? null;
  // ID가 없는 초안은 아직 저장되지 않은 새 프리셋이다.
  const dirty =
    draft !== null &&
    (draft.id === "" || JSON.stringify(draft) !== JSON.stringify(saved));

  useEffect(() => {
    onDirtyChange?.(dirty);
  }, [dirty, onDirtyChange]);

  const reload = useCallback(async () => {
    const [list, dirs] = await Promise.all([
      api.listPresets(),
      api.listDirectories(),
    ]);
    setPresets(list);
    setDirectories(dirs);
    return list;
  }, []);

  useEffect(() => {
    Promise.all([
      api.listPresets(),
      api.listDirectories(),
      api.presetDefaults(),
    ])
      .then(([list, dirs, loadedDefaults]) => {
        setPresets(list);
        setDirectories(dirs);
        setDefaults(loadedDefaults);
        setDraft((current) => current ?? list[0] ?? null);
      })
      .catch((e: unknown) => {
        setPresets((current) => current ?? []);
        setError(describeError(e));
      });
  }, []);

  /** 저장하지 않은 변경이 있으면 버릴지 확인한 뒤 실행한다. */
  function guarded(action: () => void) {
    if (dirty) setPending({ kind: "discard", then: action });
    else action();
  }

  async function run(action: () => Promise<void>) {
    setError(null);
    try {
      await action();
    } catch (e) {
      setError(describeError(e));
    }
  }

  const save = () =>
    run(async () => {
      if (draft === null) return;
      const result = await api.savePreset(draft);
      await reload();
      setDraft(result);
    });

  const duplicate = (preset: Preset) =>
    run(async () => {
      const copy = await api.duplicatePreset(
        preset.id,
        t.copyName(preset.name),
      );
      await reload();
      setDraft(copy);
    });

  const remove = (preset: Preset) =>
    run(async () => {
      await api.deletePreset(preset.id);
      const list = await reload();
      setDraft(list[0] ?? null);
    });

  const importFile = () =>
    run(async () => {
      const imported = await api.importPreset();
      if (imported === null) return;
      await reload();
      setDraft(imported);
    });

  const exportFile = (preset: Preset) =>
    run(async () => {
      await api.exportPreset(preset.id, `${preset.name}.json`);
    });

  const linked = directories.filter(
    (d) => draft !== null && draft.id !== "" && d.presetId === draft.id,
  );
  const noTasks =
    draft !== null && !draft.dedupe && !draft.versions && !draft.classify;

  return (
    <section className="page split">
      <aside className="list-pane">
        <header className="page-header">
          <h1>{t.title}</h1>
          <button
            type="button"
            onClick={() =>
              guarded(() =>
                setDraft({
                  id: "",
                  name: t.newName,
                  description: "",
                  builtIn: false,
                  dedupe: defaults?.dedupe ?? null,
                  versions: null,
                  classify: null,
                }),
              )
            }
          >
            + {t.add}
          </button>
        </header>
        {presets === null && <p className="muted">{ko.common.loading}</p>}
        <ul className="preset-list">
          {presets?.map((preset) => (
            <li key={preset.id}>
              <button
                type="button"
                className={preset.id === draft?.id ? "selected" : ""}
                aria-current={preset.id === draft?.id}
                onClick={() => guarded(() => setDraft(preset))}
              >
                {preset.name}
                {preset.builtIn && <span className="badge">{t.builtIn}</span>}
              </button>
            </li>
          ))}
        </ul>
        <button type="button" onClick={() => guarded(() => void importFile())}>
          {t.import}
        </button>
      </aside>

      <div className="detail-pane">
        {error !== null && (
          <p className="banner error" role="alert">
            {error}
          </p>
        )}
        {draft === null && presets !== null && (
          <p className="muted">{t.select}</p>
        )}
        {draft !== null && defaults !== null && (
          <>
            <header className="page-header">
              <h2>
                {draft.name || t.newName}
                {dirty && (
                  <span
                    className="dot"
                    title={t.unsaved}
                    aria-label={t.unsaved}
                  >
                    ●
                  </span>
                )}
              </h2>
              <div className="actions">
                {draft.id !== "" && (
                  <>
                    <button
                      type="button"
                      onClick={() => guarded(() => void duplicate(draft))}
                    >
                      {t.duplicate}
                    </button>
                    <button
                      type="button"
                      onClick={() => guarded(() => void exportFile(draft))}
                    >
                      {t.export}
                    </button>
                  </>
                )}
                {draft.id !== "" && !draft.builtIn && (
                  <button
                    type="button"
                    className="danger-text"
                    onClick={() =>
                      setPending({ kind: "delete", preset: draft })
                    }
                  >
                    {ko.common.delete}
                  </button>
                )}
              </div>
            </header>

            {draft.builtIn && <p className="banner">{t.builtInHint}</p>}
            {draft.id !== "" && (
              <p className="muted">
                {t.usedBy}:{" "}
                {linked.length === 0
                  ? t.usedByNone
                  : linked.map((d) => d.alias).join(", ")}
              </p>
            )}

            <PresetForm
              preset={draft}
              defaults={defaults}
              onChange={setDraft}
            />

            {noTasks && <p className="banner warning">{t.noTasks}</p>}

            {!draft.builtIn && (
              <footer className="form-footer">
                <button
                  type="button"
                  disabled={!dirty}
                  onClick={() => setDraft(saved ?? presets?.[0] ?? null)}
                >
                  {t.revert}
                </button>
                <button
                  type="button"
                  className="primary"
                  disabled={!dirty}
                  onClick={() => void save()}
                >
                  {ko.common.save}
                </button>
              </footer>
            )}
          </>
        )}
      </div>

      {pending?.kind === "discard" && (
        <ConfirmDialog
          title={t.discardTitle}
          confirmLabel={t.discard}
          danger
          onCancel={() => setPending(null)}
          onConfirm={() => {
            const { then } = pending;
            setPending(null);
            then();
          }}
        />
      )}
      {pending?.kind === "delete" && (
        <ConfirmDialog
          title={t.deleteTitle(pending.preset.name)}
          confirmLabel={ko.common.delete}
          danger
          onCancel={() => setPending(null)}
          onConfirm={() => {
            const { preset } = pending;
            setPending(null);
            void remove(preset);
          }}
        >
          {linked.length > 0 && (
            <>
              <p>{t.deleteLinked}</p>
              <ul>
                {linked.map((d) => (
                  <li key={d.id}>{d.alias}</li>
                ))}
              </ul>
            </>
          )}
        </ConfirmDialog>
      )}
    </section>
  );
}
