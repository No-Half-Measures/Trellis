import { useEffect, useRef, useState } from "react";
import { commands } from "./bindings";
import { AskpassDialog } from "./components/AskpassDialog";
import { EditorDialog } from "./components/EditorDialog";
import { RepoView } from "./components/RepoView";
import { Welcome } from "./components/Welcome";
import type { OpenedRepo } from "./lib/types";
import { errorMessage } from "./lib/format";
import { useAsync } from "./lib/useAsync";
import "./App.css";

export default function App() {
  const [tabs, setTabs] = useState<OpenedRepo[]>([]);
  // `null` shows the welcome page.
  const [active, setActive] = useState<number | null>(null);
  const git = useAsync("git", () => commands.gitInfo());
  const [startupError, setStartupError] = useState<string | null>(null);
  const startupDone = useRef(false);

  const onOpened = (repo: OpenedRepo) => {
    // Opening a repo that already has a tab switches to it instead.
    const existing = tabs.find((t) => t.path === repo.path);
    if (existing) {
      commands.closeRepo(repo.sessionId);
      setActive(existing.sessionId);
      return;
    }
    setTabs((t) => [...t, repo]);
    setActive(repo.sessionId);
  };

  useEffect(() => {
    // Guard against StrictMode's double effect run opening tabs twice.
    if (startupDone.current) return;
    startupDone.current = true;
    commands.startupPaths().then(async (paths) => {
      for (const path of paths) {
        try {
          const repo = await commands.openRepo(path);
          setTabs((t) => [...t, repo]);
          setActive(repo.sessionId);
        } catch (err) {
          setStartupError(errorMessage(err));
        }
      }
    });
  }, []);

  const closeTab = (id: number) => {
    commands.closeRepo(id);
    const remaining = tabs.filter((t) => t.sessionId !== id);
    setTabs(remaining);
    if (active === id) setActive(remaining[remaining.length - 1]?.sessionId ?? null);
  };

  const current = tabs.find((t) => t.sessionId === active);

  return (
    <div className="app">
      <nav className="tabs" aria-label="Open repositories">
        {tabs.map((t) => (
          <div
            key={t.sessionId}
            className={`tab${t.sessionId === active ? " active" : ""}`}
            title={t.path}
            onClick={() => setActive(t.sessionId)}
            onAuxClick={(e) => e.button === 1 && closeTab(t.sessionId)}
          >
            <span>{t.name}</span>
            <button
              className="tab-close"
              aria-label={`Close ${t.name}`}
              onClick={(e) => {
                e.stopPropagation();
                closeTab(t.sessionId);
              }}
            >
              ✕
            </button>
          </div>
        ))}
        <button
          className={`tab new${active === null ? " active" : ""}`}
          onClick={() => setActive(null)}
          title="Open, clone or create a repository"
        >
          +
        </button>
      </nav>

      <div className="content">
        {tabs.map((t) => (
          <RepoView key={t.sessionId} repo={t} active={t.sessionId === active} />
        ))}
        {!current && (
          <>
            {startupError && <p className="error">{startupError}</p>}
            <Welcome onOpened={onOpened} />
          </>
        )}
      </div>

      <footer className="statusbar">
        <span>{current ? current.path : ""}</span>
        <span>
          {git.error ? (
            <span className="error-text">{git.error}</span>
          ) : git.data ? (
            `git ${git.data.version}`
          ) : (
            "Locating git…"
          )}
        </span>
      </footer>
      <EditorDialog />
      <AskpassDialog />
    </div>
  );
}
