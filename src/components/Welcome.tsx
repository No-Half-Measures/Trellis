import { Channel } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { FormEvent, useState } from "react";
import { commands } from "../bindings";
import { errorMessage } from "../lib/format";
import { nextOpId } from "../lib/network";
import type { OpenedRepo, Progress } from "../lib/types";
import { useAsync } from "../lib/useAsync";

interface Props {
  onOpened: (repo: OpenedRepo) => void;
  /** Why Git cannot be used, if it can't. */
  gitError?: string;
}

export const pickFolder = async (title: string) => {
  const dir = await open({ directory: true, title });
  return typeof dir === "string" ? dir : null;
};

/** `https://host/owner/name.git` → `name`. */
const repoNameFromUrl = (url: string) =>
  url
    .trim()
    .replace(/[/\\]+$/, "")
    .split(/[/\\:]/)
    .pop()
    ?.replace(/\.git$/, "") ?? "";

function ActionIcon({ path }: { path: string }) {
  return (
    <svg
      aria-hidden="true"
      width="18"
      height="18"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.8"
      strokeLinecap="round"
      strokeLinejoin="round"
    >
      <path d={path} />
    </svg>
  );
}

function WelcomeHeader() {
  return (
    <header className="welcome-header">
      <h1>Trellis</h1>
      <svg
        aria-hidden="true"
        viewBox="0 0 360 84"
        fill="none"
        stroke="currentColor"
        strokeWidth="2"
      >
        <path d="M0 42H360" />
        <path d="M70 42C100 42 90 12 120 12H204C234 12 224 42 254 42" />
        <path stroke="var(--renamed)" d="M146 42C176 42 166 72 196 72H252C282 72 272 42 302 42" />
        <g fill="var(--panel)">
          <circle cx="70" cy="42" r="5" />
          <circle cx="132" cy="12" r="5" />
          <circle cx="190" cy="12" r="5" />
          <circle cx="146" cy="42" r="5" />
          <circle cx="218" cy="72" r="5" stroke="var(--renamed)" />
          <circle cx="254" cy="42" r="5" />
          <circle cx="302" cy="42" r="6" fill="currentColor" />
        </g>
      </svg>
    </header>
  );
}

export function Welcome({ onOpened, gitError }: Props) {
  const [recentVersion, setRecentVersion] = useState(0);
  const recent = useAsync(`recent:${recentVersion}`, () => commands.recentRepos());
  const [error, setError] = useState<string | null>(null);
  const [cloning, setCloning] = useState(false);

  const run = async (action: () => Promise<OpenedRepo | null>) => {
    setError(null);
    try {
      const repo = await action();
      if (repo) onOpened(repo);
    } catch (err) {
      setError(errorMessage(err));
    }
  };

  const openFolder = () =>
    run(async () => {
      const dir = await pickFolder("Open repository");
      return dir ? commands.openRepo(dir) : null;
    });

  const initFolder = () =>
    run(async () => {
      const dir = await pickFolder("Create a repository in this folder");
      return dir ? commands.initRepo(dir) : null;
    });

  return (
    <main className="welcome">
      <WelcomeHeader />
      {gitError && (
        <p className="error">
          Git cannot be used: {gitError}. Trellis needs Git for Windows 2.40 or newer.{" "}
          <button
            className="link"
            onClick={() => void commands.openWebPage("https://git-scm.com/download/win")}
          >
            Download it
          </button>
          , then start Trellis again.
        </p>
      )}
      <div className="welcome-actions">
        <button className="primary" onClick={openFolder}>
          <ActionIcon path="M3 18V5h7l2 3h8v3M3 19l3-8h16l-3 8Z" />
          Open repository…
        </button>
        <button onClick={() => setCloning((c) => !c)} aria-expanded={cloning}>
          <ActionIcon path="M12 3v12m-5-5 5 5 5-5M4 15v5h16v-5" />
          Clone…
        </button>
        <button onClick={initFolder}>
          <ActionIcon path="M12 5v14M5 12h14" />
          New repository…
        </button>
      </div>
      {error && <p className="error">{error}</p>}
      {cloning && <CloneForm onOpened={onOpened} />}

      <h2>Recent repositories</h2>
      {recent.data?.length === 0 && <p className="hint">Repositories you open appear here.</p>}
      <ul className="recent">
        {recent.data?.map((r) => (
          <li key={r.path}>
            <button className="recent-open" onClick={() => run(() => commands.openRepo(r.path))}>
              <strong>{r.name}</strong>
              <span className="muted">{r.path}</span>
            </button>
            <button
              className="link"
              title="Remove from recent"
              aria-label={`Remove ${r.name} from recent`}
              onClick={async () => {
                await commands.removeRecentRepo(r.path);
                setRecentVersion((v) => v + 1);
              }}
            >
              ✕
            </button>
          </li>
        ))}
      </ul>
    </main>
  );
}

function CloneForm({ onOpened }: Props) {
  const [url, setUrl] = useState("");
  const [parent, setParent] = useState("");
  const [name, setName] = useState("");
  const [progress, setProgress] = useState<Progress | null>(null);
  /** The running clone, which can be cancelled. */
  const [opId, setOpId] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);
  const folder = name || repoNameFromUrl(url);
  const dest = parent && folder ? `${parent.replace(/[/\\]+$/, "")}\\${folder}` : "";

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    const op = nextOpId();
    setOpId(op);
    setError(null);
    const channel = new Channel<Progress>();
    channel.onmessage = setProgress;
    try {
      onOpened(await commands.cloneRepo(op, url.trim(), dest, channel));
    } catch (err) {
      const e = err as { kind?: string } | undefined;
      if (e?.kind !== "cancelled") setError(errorMessage(err));
    } finally {
      setOpId(null);
      setProgress(null);
    }
  };

  return (
    <form className="clone-form" onSubmit={submit}>
      <label>
        URL
        <input
          value={url}
          onChange={(e) => setUrl(e.currentTarget.value)}
          placeholder="https://github.com/owner/repo.git"
          required
          autoFocus
        />
      </label>
      <label>
        Into folder
        <span className="row">
          <input value={parent} onChange={(e) => setParent(e.currentTarget.value)} required />
          <button
            type="button"
            onClick={async () => {
              const dir = await pickFolder("Clone into folder");
              if (dir) setParent(dir);
            }}
          >
            Browse…
          </button>
        </span>
      </label>
      <label>
        Name
        <input
          value={name}
          onChange={(e) => setName(e.currentTarget.value)}
          placeholder={repoNameFromUrl(url) || "repository"}
        />
      </label>
      {dest && <p className="muted">Clones into {dest}</p>}
      {progress && (
        <div className="progress">
          <span>{progress.phase}</span>
          <progress max={100} value={progress.percent ?? undefined} />
        </div>
      )}
      {error && <pre className="error">{error}</pre>}
      {opId === null ? (
        <button className="primary" type="submit" disabled={!url.trim() || !dest}>
          Clone
        </button>
      ) : (
        <button type="button" onClick={() => void commands.cancelOp(opId)}>
          Cancel clone
        </button>
      )}
    </form>
  );
}
