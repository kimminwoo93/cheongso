import {
  useCallback,
  useEffect,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import * as api from "./api";
import type { DirectoryView } from "./api";
import { ConfirmDialog } from "./components/ConfirmDialog";
import { getLanguage, setLanguage, strings, subscribeLanguage } from "./i18n";
import { CleanupFlow } from "./pages/CleanupFlow";
import { DirectoriesPage } from "./pages/DirectoriesPage";
import { DirectoryBrowserPage } from "./pages/DirectoryBrowserPage";
import { HistoryPage } from "./pages/HistoryPage";
import { PresetsPage } from "./pages/PresetsPage";
import { SettingsPage } from "./pages/SettingsPage";
import "./styles.css";

type Page = "directories" | "presets" | "history" | "settings";

const PAGES: Page[] = ["directories", "presets", "history", "settings"];

function App() {
  const [page, setPage] = useState<Page>("directories");
  const [leavingTo, setLeavingTo] = useState<Page | null>(null);
  const [browsing, setBrowsing] = useState<DirectoryView | null>(null);
  /** 정리 흐름(살펴보기 → 미리보기 → 실행 → 결과)이 진행 중인 디렉터리. */
  const [cleaning, setCleaning] = useState<{
    directoryIds: string[];
    quick: boolean;
  } | null>(null);
  const [historyRunId, setHistoryRunId] = useState<string | null>(null);
  const [version, setVersion] = useState<string | null>(null);
  /** 프리셋 미리보기를 보는 중이면 다른 화면으로 이동하지 않는다. */
  const [previewing, setPreviewing] = useState(false);
  // 언어가 바뀌면 화면 전체를 다시 그린다. 화면의 상태는 그대로 둔다. (FR-0008-03)
  useSyncExternalStore(subscribeLanguage, getLanguage);
  /** 저장된 언어를 알기 전에는 그리지 않는다. 영어로 잠깐 보였다가 바뀌지 않게 한다. */
  const [ready, setReady] = useState(false);
  const dirty = useRef(false);
  const onDirtyChange = useCallback((value: boolean) => {
    dirty.current = value;
  }, []);

  useEffect(() => {
    api
      .getSettings()
      .then((settings) => setLanguage(settings.language))
      // 설정을 읽지 못하면 기본 언어(영어)로 켠다. (NFR-0008-03)
      .catch(() => undefined)
      .finally(() => setReady(true));
  }, []);

  useEffect(() => {
    api
      .coreVersion()
      .then(setVersion)
      .catch(() => setVersion(null));
  }, []);

  function navigate(target: Page) {
    if (target === page) {
      setBrowsing(null);
      return;
    }
    if (target !== "history") setHistoryRunId(null);
    if (dirty.current) setLeavingTo(target);
    else setPage(target);
  }

  function showRun(runId: string) {
    setCleaning(null);
    setHistoryRunId(runId);
    setPage("history");
  }

  if (!ready) return null;

  return (
    <div className="app">
      <nav className="sidebar" aria-label={strings.appName}>
        <div className="brand">{strings.appName}</div>
        {PAGES.map((item) => (
          <button
            key={item}
            type="button"
            className={item === page ? "nav-item selected" : "nav-item"}
            aria-current={item === page ? "page" : undefined}
            // 정리 흐름 중에는 다른 화면으로 이동하지 않는다.
            disabled={cleaning !== null || previewing}
            onClick={() => navigate(item)}
          >
            {strings.nav[item]}
          </button>
        ))}
        {version !== null && <div className="version">v{version}</div>}
      </nav>
      <main>
        {cleaning !== null && (
          <CleanupFlow
            directoryIds={cleaning.directoryIds}
            quick={cleaning.quick}
            onClose={() => setCleaning(null)}
            onShowHistory={showRun}
          />
        )}
        {cleaning === null && page === "directories" && browsing === null && (
          <DirectoriesPage
            onOpen={setBrowsing}
            onClean={(directoryIds, quick = false) =>
              setCleaning({ directoryIds, quick })
            }
            onShowRun={showRun}
          />
        )}
        {cleaning === null && page === "directories" && browsing !== null && (
          <DirectoryBrowserPage
            directory={browsing}
            onBack={() => setBrowsing(null)}
          />
        )}
        {cleaning === null && page === "presets" && (
          <PresetsPage
            onDirtyChange={onDirtyChange}
            onPreviewChange={setPreviewing}
          />
        )}
        {cleaning === null && page === "history" && (
          <HistoryPage key={historyRunId} initialRunId={historyRunId} />
        )}
        {cleaning === null && page === "settings" && (
          <SettingsPage coreVersion={version} />
        )}
      </main>
      {leavingTo !== null && (
        <ConfirmDialog
          title={strings.presets.discardTitle}
          confirmLabel={strings.presets.discard}
          danger
          onCancel={() => setLeavingTo(null)}
          onConfirm={() => {
            dirty.current = false;
            setPage(leavingTo);
            setLeavingTo(null);
          }}
        />
      )}
    </div>
  );
}

export default App;
