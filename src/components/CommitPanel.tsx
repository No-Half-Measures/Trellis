import { useState } from "react";
import { commands } from "../bindings";
import { fullDate, initials, personColor, relativeTime, shortOid, splitPath } from "../lib/format";
import { listKeys } from "../lib/listKeys";
import { copyPathItems, openFileItems } from "../lib/repoActions";
import type { CommitDetails, CommitStats, FileChange, FileStat, Run } from "../lib/types";
import { useAsync } from "../lib/useAsync";
import { AiToolLogo } from "./AiToolLogo";
import type { MenuState } from "./ContextMenu";
import { FileFolder, useFileRows } from "./FileFolder";
import { FileFilter, fileMatcher } from "./FileFilter";
import { ToolbarIcon } from "./ToolbarIcon";

export type FileMode = "diff" | "file" | "history" | "blame";

interface Props {
  tree: boolean;
  onToggleTree: () => void;
  sessionId: number;
  root: string;
  onMenu: (menu: MenuState) => void;
  onSettings: () => void;
  run: Run;
  oid: string;
  refs: { name: string; kind: "local" | "remote" | "tag"; isHead: boolean }[];
  onSelectOid: (oid: string) => void;
  onOpenFile: (file: FileChange, mode: FileMode) => void;
  openPath: string | null;
}

const STATUS: Record<FileChange["status"], [string, string]> = {
  added: ["A", "added"],
  modified: ["M", "modified"],
  deleted: ["D", "deleted"],
  renamed: ["R", "renamed"],
  copied: ["C", "copied"],
};

export function CommitPanel({
  tree,
  onToggleTree,
  sessionId,
  root,
  onMenu,
  onSettings,
  run,
  oid,
  refs,
  onSelectOid,
  onOpenFile,
  openPath,
}: Props) {
  const [filter, setFilter] = useState("");
  const { data, error, loading } = useAsync<CommitDetails>(`${sessionId}:${oid}`, () =>
    commands.commitDetails(sessionId, oid),
  );
  // Loaded separately: counting lines can take a while on large commits.
  const stats = useAsync<CommitStats>(`${sessionId}:${oid}:stats`, () =>
    commands.commitStats(sessionId, oid),
  );
  const fileStats = new Map(stats.data?.files.map((f) => [f.path, f]));

  const matches = fileMatcher(filter);
  const changes = data?.files ?? [];
  const files = matches ? changes.filter(matches) : changes;
  const { rows, toggle } = useFileRows(files, tree, !!matches);

  if (error) return <p className="error">{error}</p>;
  if (loading || !data) return <p className="hint">Loading…</p>;

  const { author, committer } = data;
  const samePerson = author.email.toLowerCase() === committer.email.toLowerCase();
  const authored = relativeTime(author.time);
  const committed = relativeTime(committer.time);
  const showCommitter = !samePerson || committed !== authored;
  const dateTitle = showCommitter
    ? `Authored ${fullDate(author.time)}\nCommitted ${fullDate(committer.time)}`
    : fullDate(author.time);

  return (
    <div className="commit-panel">
      <div className="commit-sha muted">
        <ToolbarIcon name="commit" />
        <code>{shortOid(data.oid)}</code>
        <button
          title="Copy full SHA"
          aria-label="Copy full SHA"
          onClick={() => navigator.clipboard?.writeText(data.oid)}
        >
          <ToolbarIcon name="clipboard" />
        </button>
        {refs.length > 0 && (
          <div className="ref-badges">
            {refs.map(({ name, kind, isHead }) => (
              <span
                key={`${kind}:${name}`}
                className={`ref-badge${isHead ? " head" : ""}`}
                title={name}
              >
                <ToolbarIcon name={kind === "tag" ? "tag" : "branch"} />
                <span className="ref-name">{name}</span>
              </span>
            ))}
          </div>
        )}
      </div>
      <h3 className="commit-summary">{data.summary}</h3>
      {data.body && <pre className="commit-body">{data.body}</pre>}

      <hr className="commit-divider" />
      <div className="commit-person">
        <span
          className="avatar large"
          aria-hidden
          style={{ background: personColor(author.email) }}
        >
          {initials(author.name)}
        </span>
        <div>
          <div>
            <strong>{author.name}</strong> <span className="muted">{author.email}</span>
          </div>
          <div className="muted" title={dateTitle}>
            Authored {authored} · {fullDate(author.time)}
            {showCommitter && " · committed"}
            {!samePerson && ` by ${committer.name}`}
            {committed !== authored && ` ${committed}`}
          </div>
        </div>
      </div>

      {data.coAuthors.map(({ name, email, tool }) => (
        <div className="commit-coauthor" key={email}>
          {tool ? (
            <AiToolLogo tool={tool} size={14} />
          ) : (
            <span className="avatar" aria-hidden style={{ background: personColor(email) }}>
              {initials(name)}
            </span>
          )}
          <span>
            Co-authored by <strong>{name}</strong> <span className="muted">{email}</span>
          </span>
        </div>
      ))}

      {data.parents.length > 0 && (
        <>
          <hr className="commit-divider" />
          <div className="muted">
            {data.parents.length > 1 ? "Parents" : "Parent"}{" "}
            {data.parents.map((p) => (
              <button key={p} className="link mono" onClick={() => onSelectOid(p)}>
                {shortOid(p)}
              </button>
            ))}
          </div>
        </>
      )}

      <hr className="commit-divider" />
      <h4 className="files-title">
        <span>
          {matches && `${files.length} OF `}
          {data.files.length} {data.files.length === 1 ? "FILE" : "FILES"} CHANGED
          {data.parents.length > 1 && " (vs. first parent)"}
        </span>
        {stats.data && (
          <span
            className="line-stats"
            title={`${stats.data.added} line${stats.data.added === 1 ? "" : "s"} added, ${stats.data.removed} removed`}
          >
            <span className="added">+{stats.data.added}</span>
            <span className="removed">−{stats.data.removed}</span>
          </span>
        )}
      </h4>
      {data.files.length > 1 && (
        <FileFilter tree={tree} onToggleTree={onToggleTree} value={filter} onChange={setFilter} />
      )}
      {matches && files.length === 0 && <p className="muted small">No files match.</p>}
      <ul
        className={tree ? "file-list file-tree" : "file-list"}
        onKeyDown={listKeys(".file-path, .file-folder")}
      >
        {rows.map((row, i) => {
          if (!("file" in row))
            return (
              <FileFolder
                key={"folder:" + row.path}
                row={row}
                first={i === 0}
                toggle={toggle}
                onMenu={onMenu}
                items={() => copyPathItems(root, [row.path])}
              />
            );
          const { file, depth } = row;
          const [dir, name] = splitPath(file.path);
          const [letter, cls] = STATUS[file.status];
          return (
            <li
              key={"file:" + file.path}
              style={depth ? { paddingLeft: 14 + depth * 16 } : undefined}
              className={file.path === openPath ? "selected" : undefined}
              onClick={() => onOpenFile(file, "diff")}
              onContextMenu={(e) => {
                e.preventDefault();
                onMenu({
                  x: e.clientX,
                  y: e.clientY,
                  items: [
                    { label: "History", onSelect: () => onOpenFile(file, "history") },
                    {
                      label: "Blame",
                      disabled: file.status === "deleted",
                      onSelect: () => onOpenFile(file, "blame"),
                    },
                    "separator",
                    ...openFileItems({ sessionId, run, onSettings }, file),
                    "separator",
                    ...copyPathItems(root, [file.path]),
                  ],
                });
              }}
              title={file.oldPath ? `${file.oldPath} → ${file.path}` : file.path}
            >
              <span className={`status ${cls}`} role="img" aria-label={file.status}>
                {letter}
              </span>
              {/* RTL truncates the start of long paths; <bdi> keeps the text itself LTR. */}
              <button
                className="row-button file-path"
                tabIndex={i === 0 ? 0 : -1}
                aria-current={file.path === openPath || undefined}
              >
                <bdi>
                  {!tree && <span className="muted">{dir}</span>}
                  {name}
                </bdi>
              </button>
              <FileLineStats stat={fileStats.get(file.path)} />
              <span className="file-actions">
                <button
                  onClick={(e) => {
                    e.stopPropagation();
                    onOpenFile(file, "history");
                  }}
                >
                  History
                </button>
                {file.status !== "deleted" && (
                  <button
                    onClick={(e) => {
                      e.stopPropagation();
                      onOpenFile(file, "blame");
                    }}
                  >
                    Blame
                  </button>
                )}
              </span>
            </li>
          );
        })}
      </ul>
    </div>
  );
}

function FileLineStats({ stat }: { stat: FileStat | undefined }) {
  if (!stat) return null;
  if (stat.added === null || stat.removed === null)
    return <span className="line-stats muted">binary</span>;
  return (
    <span className="line-stats">
      {stat.added > 0 && <span className="added">+{stat.added}</span>}
      {stat.removed > 0 && <span className="removed">−{stat.removed}</span>}
    </span>
  );
}
