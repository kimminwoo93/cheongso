// 프리셋 편집 폼. docs/wireframes/SCR-02-presets.md

import { useId } from "react";
import type { ReactNode } from "react";
import type {
  Category,
  ClassifyRule,
  ClassifySettings,
  Condition,
  DedupeSettings,
  Preset,
  PresetDefaults,
  VersionSettings,
} from "../api";
import { splitList } from "../format";
import { strings } from "../i18n";
import { plainText } from "../plainText";

type Props = {
  preset: Preset;
  defaults: PresetDefaults;
  onChange: (preset: Preset) => void;
};

const KB = 1024;

export function PresetForm({ preset, defaults, onChange }: Props) {
  const set = (change: Partial<Preset>) => onChange({ ...preset, ...change });
  return (
    <fieldset className="preset-form" disabled={preset.builtIn}>
      <label className="field">
        <span>{strings.presets.name}</span>
        <input
          {...plainText}
          value={preset.name}
          onChange={(event) => set({ name: event.target.value })}
        />
      </label>
      <label className="field">
        <span>{strings.presets.description}</span>
        <input
          {...plainText}
          value={preset.description}
          onChange={(event) => set({ description: event.target.value })}
        />
      </label>
      <p className="muted">{strings.presets.taskOrder}</p>

      <TaskSection
        title={strings.dedupe.title}
        enabled={preset.dedupe !== null}
        onToggle={(on) => set({ dedupe: on ? defaults.dedupe : null })}
      >
        {preset.dedupe && (
          <DedupeFields
            value={preset.dedupe}
            onChange={(dedupe) => set({ dedupe })}
          />
        )}
      </TaskSection>

      <TaskSection
        title={strings.versions.title}
        enabled={preset.versions !== null}
        onToggle={(on) => set({ versions: on ? defaults.versions : null })}
      >
        {preset.versions && (
          <VersionFields
            value={preset.versions}
            onChange={(versions) => set({ versions })}
          />
        )}
      </TaskSection>

      <TaskSection
        title={strings.classify.title}
        enabled={preset.classify !== null}
        onToggle={(on) => set({ classify: on ? defaults.classify : null })}
      >
        {preset.classify && (
          <ClassifyFields
            value={preset.classify}
            variables={defaults.variables}
            onChange={(classify) => set({ classify })}
          />
        )}
      </TaskSection>
    </fieldset>
  );
}

function TaskSection(props: {
  title: string;
  enabled: boolean;
  onToggle: (enabled: boolean) => void;
  children: ReactNode;
}) {
  return (
    <section className="task">
      <label className="task-title">
        <input
          type="checkbox"
          checked={props.enabled}
          onChange={(event) => props.onToggle(event.target.checked)}
        />
        <strong>{props.title}</strong>
      </label>
      {props.enabled && <div className="task-body">{props.children}</div>}
    </section>
  );
}

function NumberInput(props: {
  label: string;
  value: number;
  onChange: (value: number) => void;
}) {
  return (
    <label className="field">
      <span>{props.label}</span>
      <input
        type="number"
        min={0}
        value={props.value}
        onChange={(event) =>
          props.onChange(Math.max(0, Math.floor(Number(event.target.value))))
        }
      />
    </label>
  );
}

function DedupeFields(props: {
  value: DedupeSettings;
  onChange: (value: DedupeSettings) => void;
}) {
  const { value, onChange } = props;
  const t = strings.dedupe;
  return (
    <>
      <label className="field">
        <span>{t.keep}</span>
        <select
          value={value.keep}
          onChange={(event) =>
            onChange({
              ...value,
              keep: event.target.value as DedupeSettings["keep"],
            })
          }
        >
          {Object.entries(t.keepOptions).map(([key, label]) => (
            <option key={key} value={key}>
              {label}
            </option>
          ))}
        </select>
      </label>
      <NumberInput
        label={t.minSize}
        value={Math.round(value.minSizeBytes / KB)}
        onChange={(kb) => onChange({ ...value, minSizeBytes: kb * KB })}
      />
      <label className="field">
        <span>{t.removal}</span>
        <select
          value={value.removal.kind}
          onChange={(event) =>
            onChange({
              ...value,
              removal:
                event.target.value === "archive"
                  ? {
                      kind: "archive",
                      folder: strings.defaults.duplicatesFolder,
                    }
                  : { kind: "trash" },
            })
          }
        >
          <option value="trash">{t.toTrash}</option>
          <option value="archive">{t.toArchive}</option>
        </select>
      </label>
      {value.removal.kind === "archive" && (
        <label className="field">
          <span>{t.archiveFolder}</span>
          <input
            {...plainText}
            value={value.removal.folder}
            onChange={(event) =>
              onChange({
                ...value,
                removal: { kind: "archive", folder: event.target.value },
              })
            }
          />
        </label>
      )}
    </>
  );
}

function VersionFields(props: {
  value: VersionSettings;
  onChange: (value: VersionSettings) => void;
}) {
  const { value, onChange } = props;
  const t = strings.versions;
  const customId = useId();
  const marker = (
    key: "copyNumber" | "versionSuffix" | "copyLabel" | "dateSuffix",
  ) => (
    <label className="check">
      <input
        type="checkbox"
        checked={value.markers[key]}
        onChange={(event) =>
          onChange({
            ...value,
            markers: { ...value.markers, [key]: event.target.checked },
          })
        }
      />
      {t[key]}
    </label>
  );
  return (
    <>
      <p className="group-label">{t.markers}</p>
      {marker("copyNumber")}
      {marker("versionSuffix")}
      {marker("copyLabel")}
      {marker("dateSuffix")}
      <label className="field">
        <span>{t.statusSuffix}</span>
        <ListInput
          value={value.markers.statusSuffix}
          onChange={(statusSuffix) =>
            onChange({ ...value, markers: { ...value.markers, statusSuffix } })
          }
        />
      </label>
      <label className="field">
        <span>{t.custom}</span>
        <textarea
          {...plainText}
          rows={Math.max(2, value.markers.custom.length + 1)}
          aria-describedby={`${customId}-hint`}
          value={value.markers.custom.join("\n")}
          onChange={(event) =>
            onChange({
              ...value,
              markers: {
                ...value.markers,
                // 빈 줄은 저장할 때 코어가 버린다. 여기서 버리면 줄을 바꿀 수 없다.
                custom:
                  event.target.value === ""
                    ? []
                    : event.target.value.split("\n"),
              },
            })
          }
        />
      </label>
      <p id={`${customId}-hint`} className="muted">
        {t.customHint}
      </p>
      <NumberInput
        label={t.keepPrevious}
        value={value.keepPrevious}
        onChange={(keepPrevious) => onChange({ ...value, keepPrevious })}
      />
      <label className="field">
        <span>{t.removal}</span>
        <select
          value={value.removal}
          onChange={(event) =>
            onChange({
              ...value,
              removal: event.target.value as VersionSettings["removal"],
            })
          }
        >
          <option value="archive">{strings.dedupe.toArchive}</option>
          <option value="trash">{strings.dedupe.toTrash}</option>
        </select>
      </label>
      {value.removal === "archive" && (
        <label className="field">
          <span>{t.archiveFolder}</span>
          <input
            {...plainText}
            value={value.archiveFolder}
            onChange={(event) =>
              onChange({ ...value, archiveFolder: event.target.value })
            }
          />
        </label>
      )}
      <label className="check">
        <input
          type="checkbox"
          checked={value.stripMarkerFromLatest}
          onChange={(event) =>
            onChange({ ...value, stripMarkerFromLatest: event.target.checked })
          }
        />
        {t.stripMarker}
      </label>
    </>
  );
}

/**
 * 쉼표로 구분한 목록 입력. 입력 중인 글자(끝의 쉼표 등)를 잃지 않도록
 * 포커스를 잃을 때만 목록으로 바꾼다.
 */
function ListInput(props: {
  value: string[];
  onChange: (value: string[]) => void;
  placeholder?: string;
  label?: string;
}) {
  const text = props.value.join(", ");
  return (
    <input
      {...plainText}
      key={text}
      defaultValue={text}
      placeholder={props.placeholder}
      aria-label={props.label}
      onBlur={(event) => props.onChange(splitList(event.target.value))}
    />
  );
}

function ClassifyFields(props: {
  value: ClassifySettings;
  variables: string[];
  onChange: (value: ClassifySettings) => void;
}) {
  const { value, onChange } = props;
  const t = strings.classify;
  const setRules = (rules: ClassifyRule[]) => onChange({ ...value, rules });
  const setCategories = (categories: Category[]) =>
    onChange({ ...value, categories });

  function moveRule(index: number, offset: number) {
    const rules = [...value.rules];
    const [rule] = rules.splice(index, 1);
    rules.splice(index + offset, 0, rule);
    setRules(rules);
  }

  return (
    <>
      <p className="group-label">{t.rules}</p>
      {value.rules.length === 0 && <p className="muted">{t.noRules}</p>}
      <ol className="rules">
        {value.rules.map((rule, index) => (
          <li key={rule.id || `new-${index}`} className="rule">
            <RuleEditor
              rule={rule}
              position={index + 1}
              categories={value.categories}
              variables={props.variables}
              onChange={(changed) =>
                setRules(value.rules.map((r, i) => (i === index ? changed : r)))
              }
            />
            <div className="rule-actions">
              <button
                type="button"
                disabled={index === 0}
                onClick={() => moveRule(index, -1)}
                aria-label={t.ruleAction(String(index + 1), t.moveUp)}
              >
                ↑
              </button>
              <button
                type="button"
                disabled={index === value.rules.length - 1}
                onClick={() => moveRule(index, 1)}
                aria-label={t.ruleAction(String(index + 1), t.moveDown)}
              >
                ↓
              </button>
              <button
                type="button"
                className="danger-text"
                onClick={() =>
                  setRules(value.rules.filter((_, i) => i !== index))
                }
                aria-label={t.ruleAction(String(index + 1), t.removeRule)}
              >
                ✕
              </button>
            </div>
          </li>
        ))}
      </ol>
      <button
        type="button"
        onClick={() =>
          setRules([
            ...value.rules,
            {
              id: "",
              conditions: [defaultCondition("category", value.categories)],
              target: "",
            },
          ])
        }
      >
        + {t.addRule}
      </button>

      <details className="categories">
        <summary>{t.categories}</summary>
        {value.categories.map((category, index) => (
          <div key={index} className="category">
            <input
              {...plainText}
              aria-label={`${t.categoryName} ${index + 1}`}
              value={category.name}
              onChange={(event) =>
                setCategories(
                  value.categories.map((c, i) =>
                    i === index ? { ...c, name: event.target.value } : c,
                  ),
                )
              }
            />
            <ListInput
              label={`${category.name} ${t.kinds.extension}`}
              value={category.extensions}
              placeholder={t.extensionsHint}
              onChange={(extensions) =>
                setCategories(
                  value.categories.map((c, i) =>
                    i === index ? { ...c, extensions } : c,
                  ),
                )
              }
            />
            <button
              type="button"
              className="danger-text"
              aria-label={`${category.name} ${t.removeCategory}`}
              onClick={() =>
                setCategories(value.categories.filter((_, i) => i !== index))
              }
            >
              ✕
            </button>
          </div>
        ))}
        <button
          type="button"
          onClick={() =>
            setCategories([...value.categories, { name: "", extensions: [] }])
          }
        >
          + {t.addCategory}
        </button>
      </details>

      <label className="field">
        <span>{t.unmatched}</span>
        <select
          value={value.unmatched.kind}
          onChange={(event) =>
            onChange({
              ...value,
              unmatched:
                event.target.value === "move"
                  ? { kind: "move", folder: strings.defaults.unmatchedFolder }
                  : { kind: "leave" },
            })
          }
        >
          <option value="leave">{t.leave}</option>
          <option value="move">{t.moveTo}</option>
        </select>
      </label>
      {value.unmatched.kind === "move" && (
        <label className="field">
          <span>{t.unmatchedFolder}</span>
          <input
            {...plainText}
            value={value.unmatched.folder}
            onChange={(event) =>
              onChange({
                ...value,
                unmatched: { kind: "move", folder: event.target.value },
              })
            }
          />
        </label>
      )}
      <label className="field">
        <span>{t.onConflict}</span>
        <select
          value={value.onConflict}
          onChange={(event) =>
            onChange({
              ...value,
              onConflict: event.target.value as ClassifySettings["onConflict"],
            })
          }
        >
          <option value="rename">{t.rename}</option>
          <option value="skip">{t.skip}</option>
        </select>
      </label>
      <label className="field">
        <span>{t.dateSource}</span>
        <select
          value={value.dateSource}
          onChange={(event) =>
            onChange({
              ...value,
              dateSource: event.target.value as ClassifySettings["dateSource"],
            })
          }
        >
          <option value="modified">{t.modified}</option>
          <option value="created">{t.created}</option>
          <option value="captured">{t.captured}</option>
        </select>
      </label>
      <NumberInput
        label={t.skipRecent}
        value={value.skipRecentMinutes}
        onChange={(skipRecentMinutes) =>
          onChange({ ...value, skipRecentMinutes })
        }
      />
    </>
  );
}

/**
 * 이름 조건의 일치 방식을 바꾼다. 정규식으로 바꿀 때는 쓰던 글자가 같은 뜻으로 남도록 옮긴다.
 * 그대로 두면 `(1)` 같은 글자가 정규식 문법으로 읽혀 훨씬 많은 파일과 맞게 된다.
 */
function withNameMatch(
  condition: Extract<Condition, { kind: "name" }>,
  match: Extract<Condition, { kind: "name" }>["match"],
): Condition {
  if (match !== "regex" || condition.match === "regex") {
    return { ...condition, match };
  }
  const literal = condition.text.trim().replace(/[\\^$.*+?()[\]{}|]/g, "\\$&");
  const text =
    literal === ""
      ? ""
      : condition.match === "startsWith"
        ? `^${literal}`
        : condition.match === "endsWith"
          ? `${literal}$`
          : literal;
  return { ...condition, match, text };
}

function defaultCondition(
  kind: Condition["kind"],
  categories: Category[],
): Condition {
  switch (kind) {
    case "category":
      return { kind, name: categories[0]?.name ?? "" };
    case "extension":
      return { kind, anyOf: [] };
    case "name":
      return { kind, match: "contains", text: "" };
    case "modifiedBefore":
      return { kind, days: 30 };
    case "size":
      return { kind, minBytes: KB * KB, maxBytes: null };
  }
}

function RuleEditor(props: {
  rule: ClassifyRule;
  position: number;
  categories: Category[];
  variables: string[];
  onChange: (rule: ClassifyRule) => void;
}) {
  const { rule, onChange } = props;
  const t = strings.classify;
  const setCondition = (index: number, condition: Condition) =>
    onChange({
      ...rule,
      conditions: rule.conditions.map((c, i) => (i === index ? condition : c)),
    });

  return (
    <div className="rule-editor">
      {rule.conditions.map((condition, index) => (
        <div key={index} className="condition">
          <select
            aria-label={t.conditionKind(
              String(props.position),
              String(index + 1),
            )}
            value={condition.kind}
            onChange={(event) =>
              setCondition(
                index,
                defaultCondition(
                  event.target.value as Condition["kind"],
                  props.categories,
                ),
              )
            }
          >
            {Object.entries(t.kinds).map(([kind, label]) => (
              <option key={kind} value={kind}>
                {label}
              </option>
            ))}
          </select>
          <ConditionFields
            condition={condition}
            categories={props.categories}
            onChange={(changed) => setCondition(index, changed)}
          />
          <button
            type="button"
            className="danger-text"
            aria-label={t.conditionRemove(
              String(props.position),
              String(index + 1),
            )}
            disabled={rule.conditions.length === 1}
            onClick={() =>
              onChange({
                ...rule,
                conditions: rule.conditions.filter((_, i) => i !== index),
              })
            }
          >
            ✕
          </button>
        </div>
      ))}
      <button
        type="button"
        className="link"
        onClick={() =>
          onChange({
            ...rule,
            conditions: [
              ...rule.conditions,
              defaultCondition("extension", props.categories),
            ],
          })
        }
      >
        + {t.addCondition}
      </button>
      <label className="field">
        <span>→ {t.target}</span>
        <input
          {...plainText}
          aria-label={t.ruleAction(String(props.position), t.target)}
          value={rule.target}
          onChange={(event) =>
            onChange({ ...rule, target: event.target.value })
          }
        />
      </label>
      <div className="variables">
        {props.variables.map((variable) => (
          <button
            key={variable}
            type="button"
            className="chip"
            onClick={() =>
              onChange({ ...rule, target: `${rule.target}{${variable}}` })
            }
          >
            {`{${variable}}`}
          </button>
        ))}
      </div>
    </div>
  );
}

function ConditionFields(props: {
  condition: Condition;
  categories: Category[];
  onChange: (condition: Condition) => void;
}) {
  const { condition, onChange } = props;
  const t = strings.classify;
  const hintId = useId();
  const toKb = (bytes: number | null) =>
    bytes === null ? "" : String(Math.round(bytes / KB));
  const fromKb = (text: string) =>
    text.trim() === "" ? null : Math.max(0, Math.floor(Number(text))) * KB;

  switch (condition.kind) {
    case "category":
      return (
        <select
          aria-label={t.kinds.category}
          value={condition.name}
          onChange={(event) =>
            onChange({ ...condition, name: event.target.value })
          }
        >
          {props.categories.map((category) => (
            <option key={category.name} value={category.name}>
              {category.name}
            </option>
          ))}
        </select>
      );
    case "extension":
      return (
        <ListInput
          label={t.kinds.extension}
          value={condition.anyOf}
          placeholder={t.extensionsHint}
          onChange={(anyOf) => onChange({ ...condition, anyOf })}
        />
      );
    case "name":
      return (
        <>
          <input
            {...plainText}
            aria-label={t.kinds.name}
            aria-describedby={
              condition.match === "regex" ? `${hintId}-regex` : undefined
            }
            maxLength={condition.match === "regex" ? 200 : undefined}
            value={condition.text}
            onChange={(event) =>
              onChange({ ...condition, text: event.target.value })
            }
          />
          <select
            aria-label={t.nameMatchLabel}
            value={condition.match}
            onChange={(event) =>
              onChange(
                withNameMatch(
                  condition,
                  event.target.value as typeof condition.match,
                ),
              )
            }
          >
            {Object.entries(t.nameMatch).map(([mode, label]) => (
              <option key={mode} value={mode}>
                {label}
              </option>
            ))}
          </select>
          {condition.match === "regex" && (
            <span id={`${hintId}-regex`} className="muted">
              {t.regexHint}
            </span>
          )}
        </>
      );
    case "modifiedBefore":
      return (
        <label className="inline">
          <input
            type="number"
            min={1}
            value={condition.days}
            onChange={(event) =>
              onChange({
                ...condition,
                days: Math.max(1, Math.floor(Number(event.target.value))),
              })
            }
          />
          {t.daysBefore}
        </label>
      );
    case "size":
      return (
        <>
          <input
            type="number"
            min={0}
            aria-label={t.minKb}
            placeholder={t.minKb}
            value={toKb(condition.minBytes)}
            onChange={(event) =>
              onChange({ ...condition, minBytes: fromKb(event.target.value) })
            }
          />
          <input
            type="number"
            min={0}
            aria-label={t.maxKb}
            placeholder={t.maxKb}
            value={toKb(condition.maxBytes)}
            onChange={(event) =>
              onChange({ ...condition, maxBytes: fromKb(event.target.value) })
            }
          />
        </>
      );
  }
}
