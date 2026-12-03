import { useCallback, useEffect, useRef, useState } from "react";
import * as api from "./api";
import { ConfirmDialog } from "./components/ConfirmDialog";
import { ko } from "./i18n/ko";
import type { DirectoryView } from "./api";
import { DirectoryBrowserPage } from "./pages/DirectoryBrowserPage";
import { DirectoriesPage } from "./pages/DirectoriesPage";
import { PresetsPage } from "./pages/PresetsPage";
import "./styles.css";

type Page = "directories" | "presets";

const PAGES: Page[] = ["directories", "presets"];

function App() {
  const [page, setPage] = useState<Page>("directories");
  const [leavingTo, setLeavingTo] = useState<Page | null>(null);
  const [browsing, setBrowsing] = useState<DirectoryView | null>(null);
  const [version, setVersion] = useState<string | null>(null);
  const dirty = useRef(false);
  const onDirtyChange = useCallback((value: boolean) => {
    dirty.current = value;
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
    if (dirty.current) setLeavingTo(target);
    else setPage(target);
  }

  return (
    <div className="app">
      <nav className="sidebar" aria-label={ko.appName}>
        <div className="brand">{ko.appName}</div>
        {PAGES.map((item) => (
          <button
            key={item}
            type="button"
            className={item === page ? "nav-item selected" : "nav-item"}
            aria-current={item === page ? "page" : undefined}
            onClick={() => navigate(item)}
          >
            {ko.nav[item]}
          </button>
        ))}
        {version !== null && <div className="version">v{version}</div>}
      </nav>
      <main>
        {page === "directories" && browsing === null && (
          <DirectoriesPage onOpen={setBrowsing} />
        )}
        {page === "directories" && browsing !== null && (
          <DirectoryBrowserPage
            directory={browsing}
            onBack={() => setBrowsing(null)}
          />
        )}
        {page === "presets" && <PresetsPage onDirtyChange={onDirtyChange} />}
      </main>
      {leavingTo !== null && (
        <ConfirmDialog
          title={ko.presets.discardTitle}
          confirmLabel={ko.presets.discard}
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
