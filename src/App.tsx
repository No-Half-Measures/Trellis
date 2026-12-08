import { FormEvent, useEffect, useState } from "react";
import { gitInfo, openRepo, RepoSummary } from "./lib/ipc";
import "./App.css";

export default function App() {
  const [gitVersion, setGitVersion] = useState<string>();
  const [path, setPath] = useState("");
  const [repo, setRepo] = useState<RepoSummary>();
  const [error, setError] = useState<string>();

  useEffect(() => {
    gitInfo().then((info) => setGitVersion(info.version), (e) => setError(String(e)));
  }, []);

  async function onOpen(e: FormEvent) {
    e.preventDefault();
    setError(undefined);
    try {
      setRepo(await openRepo(path));
    } catch (err) {
      setRepo(undefined);
      setError(String(err));
    }
  }

  const head = repo?.head;

  return (
    <div className="app">
      <header className="toolbar">
        <form onSubmit={onOpen} className="open-form">
          <input
            value={path}
            onChange={(e) => setPath(e.currentTarget.value)}
            placeholder="Path to a repository"
            aria-label="Repository path"
          />
          <button type="submit" disabled={!path}>
            Open
          </button>
        </form>
      </header>

      <aside className="sidebar">
        <h2>Local</h2>
        {head && <div className="ref">{head.branch ?? "(detached HEAD)"}</div>}
      </aside>

      <main className="graph">
        {error && <p className="error">{error}</p>}
        {head && (
          <div className="commit-row">
            <span className="node" />
            <span className="subject">{head.summary ?? "No commits yet"}</span>
            <code className="oid">{head.oid?.slice(0, 7)}</code>
          </div>
        )}
        {!repo && !error && <p className="hint">Open a repository to see its history.</p>}
      </main>

      <aside className="details">
        <h2>Details</h2>
        {repo && <p className="path">{repo.workdir ?? repo.gitDir}</p>}
      </aside>

      <footer className="statusbar">{gitVersion ? `git ${gitVersion}` : "Locating git…"}</footer>
    </div>
  );
}
