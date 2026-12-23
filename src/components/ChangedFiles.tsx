import { useState } from "react";
import { splitPath } from "../lib/format";
import { listKeys } from "../lib/listKeys";
import { copyPathItems, openFileItems } from "../lib/repoActions";
import type { CommitStats, FileChange, FileStat, Run } from "../lib/types";
import type { MenuState } from "./ContextMenu";
import { FileFolder, useFileRows } from "./FileFolder";
import { FileFilter, fileMatcher } from "./FileFilter";

export type FileMode = "diff" | "file" | "history" | "blame";

export interface FileListProps {
  tree: boolean;
  onToggleTree: () => void;
  sessionId: number;
  root: string;
  onMenu: (menu: MenuState) => void;
  onSettings: () => void;
  run: Run;
  onOpenFile: (file: FileChange, mode: FileMode) => void;
  openPath: string | null;
}

interface Props extends FileListProps {
  changes: FileChange[];
  stats?: CommitStats;
  merge?: boolean;
  workingTree?: boolean;
}

const STATUS: Record<FileChange["status"], [string, string]> = {
  added: ["A", "added"],
  modified: ["M", "modified"],
  deleted: ["D", "deleted"],
  renamed: ["R", "renamed"],
  copied: ["C", "copied"],
};

export function ChangedFiles({
  tree,
  onToggleTree,
  sessionId,
  root,
  onMenu,
  onSettings,
  run,
  onOpenFile,
  openPath,
  changes,
  stats,
  merge,
  workingTree,
}: Props) {
  const [filter, setFilter] = useState("");
  const fileStats = new Map(stats?.files.map((f) => [f.path, f]));

  const matches = fileMatcher(filter);
  const files = matches ? changes.filter(matches) : changes;
  const { rows, toggle } = useFileRows(files, tree, !!matches);

  return (
    <>
      <h4 className="files-title">
        <span>
          {matches && `${files.length} OF `}
          {changes.length} {changes.length === 1 ? "FILE" : "FILES"} CHANGED
          {merge && " (vs. first parent)"}
        </span>
        {stats && (
          <span
            className="line-stats"
            title={`${stats.added} line${stats.added === 1 ? "" : "s"} added, ${stats.removed} removed`}
          >
            <span className="added">+{stats.added}</span>
            <span className="removed">−{stats.removed}</span>
          </span>
        )}
      </h4>
      {(changes.length > 1 || filter) && (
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
                    ...(workingTree
                      ? []
                      : ([
                          { label: "History", onSelect: () => onOpenFile(file, "history") },
                          {
                            label: "Blame",
                            disabled: file.status === "deleted",
                            onSelect: () => onOpenFile(file, "blame"),
                          },
                          "separator",
                        ] as const)),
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
              {!workingTree && (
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
              )}
            </li>
          );
        })}
      </ul>
    </>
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
