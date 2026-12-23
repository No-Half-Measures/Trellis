import { useVirtualizer } from "@tanstack/react-virtual";
import { useRef, useState } from "react";
import { commands } from "../bindings";
import { loadPref, relativeTime, savePref, shortOid } from "../lib/format";
import { listKeys } from "../lib/listKeys";
import type { Blame, FileHistoryEntry } from "../lib/types";
import { useAsync } from "../lib/useAsync";
import type { FileMode } from "./ChangedFiles";
import { BlobView, DiffLayout, DiffView } from "./DiffView";

export interface OpenFile {
  oid: string;
  path: string;
  oldPath: string | null;
  mode: FileMode;
  comparison?: { base: string; to: string | null };
}

interface Props {
  sessionId: number;
  file: OpenFile;
  workTick: number;
  onMode: (mode: FileMode) => void;
  onClose: () => void;
  onSelectOid: (oid: string) => void;
}

const MODES: [FileMode, string][] = [
  ["diff", "Diff"],
  ["file", "File"],
  ["history", "History"],
  ["blame", "Blame"],
];
const LAYOUTS = ["split", "unified"] as const;

export function FileView({ sessionId, file, workTick, onMode, onClose, onSelectOid }: Props) {
  const { comparison } = file;
  const [layout, setLayout] = useState<DiffLayout>(() => loadPref("diffLayout", "split", LAYOUTS));
  const changeLayout = (l: DiffLayout) => {
    setLayout(l);
    savePref("diffLayout", l);
  };

  return (
    <div className="file-view">
      <div className="file-toolbar">
        <button onClick={onClose} title="Back to graph (Esc)">
          ← Graph
        </button>
        <span className="file-title" title={file.path}>
          {file.path}
          <code className="muted">
            {" "}
            @{" "}
            {comparison
              ? shortOid(comparison.base) +
                " → " +
                (comparison.to ? shortOid(comparison.to) : "working tree")
              : shortOid(file.oid)}
          </code>
        </span>
        {comparison?.to !== null && (
          <span className="segmented">
            {MODES.map(([m, label]) => (
              <button key={m} aria-pressed={file.mode === m} onClick={() => onMode(m)}>
                {label}
              </button>
            ))}
          </span>
        )}
        {(file.mode === "diff" || file.mode === "history") && (
          <span className="segmented">
            {LAYOUTS.map((l) => (
              <button key={l} aria-pressed={layout === l} onClick={() => changeLayout(l)}>
                {l === "split" ? "Split" : "Unified"}
              </button>
            ))}
          </span>
        )}
      </div>
      <div className="file-body">
        {file.mode === "diff" && (
          <Diff
            comparison={comparison}
            workTick={workTick}
            sessionId={sessionId}
            oid={file.oid}
            path={file.path}
            oldPath={file.oldPath}
            layout={layout}
          />
        )}
        {file.mode === "file" && <FileAt sessionId={sessionId} oid={file.oid} path={file.path} />}
        {file.mode === "history" && (
          <History sessionId={sessionId} file={file} layout={layout} onSelectOid={onSelectOid} />
        )}
        {file.mode === "blame" && (
          <BlameView
            sessionId={sessionId}
            oid={file.oid}
            path={file.path}
            onSelectOid={onSelectOid}
          />
        )}
      </div>
    </div>
  );
}

function Diff(props: {
  comparison?: OpenFile["comparison"];
  workTick?: number;
  sessionId: number;
  oid: string;
  path: string;
  oldPath: string | null;
  layout: DiffLayout;
}) {
  const { sessionId, oid, path, oldPath, layout, comparison, workTick } = props;
  const group = JSON.stringify([sessionId, oid, path, oldPath, comparison]);
  const { data, error } = useAsync(
    comparison?.to === null ? group + workTick : group,
    () =>
      comparison
        ? commands.compareFile(sessionId, comparison.base, comparison.to, path, oldPath)
        : commands.fileDiff(sessionId, oid, path, oldPath),
    group,
  );
  if (error) return <p className="error">{error}</p>;
  if (!data) return <p className="hint">Loading…</p>;
  return <DiffView diff={data} path={path} layout={layout} />;
}

function FileAt({ sessionId, oid, path }: { sessionId: number; oid: string; path: string }) {
  const { data, error } = useAsync(`${sessionId}:${oid}:${path}`, () =>
    commands.fileAt(sessionId, oid, path),
  );
  if (error) return <p className="error">{error}</p>;
  if (!data) return <p className="hint">Loading…</p>;
  return <BlobView blob={data} path={path} />;
}

function History(props: {
  sessionId: number;
  file: OpenFile;
  layout: DiffLayout;
  onSelectOid: (oid: string) => void;
}) {
  const { sessionId, file, layout, onSelectOid } = props;
  const { data, error } = useAsync<FileHistoryEntry[]>(
    `${sessionId}:${file.oid}:${file.path}`,
    () => commands.fileHistory(sessionId, file.oid, file.path),
  );
  const [picked, setPicked] = useState<string | null>(null);
  if (error) return <p className="error">{error}</p>;
  if (!data) return <p className="hint">Loading…</p>;
  if (data.length === 0) return <p className="hint">No history for this path.</p>;
  const entry = data.find((e) => e.oid === picked) ?? data[0];

  return (
    <div className="history">
      <ul className="history-list" onKeyDown={listKeys(".history-summary")}>
        {data.map((e, i) => (
          <li
            key={e.oid}
            className={e === entry ? "selected" : undefined}
            onClick={() => setPicked(e.oid)}
          >
            <button
              className="row-button history-summary"
              tabIndex={i === 0 ? 0 : -1}
              aria-current={e === entry || undefined}
            >
              {e.summary}
            </button>
            <div className="muted">
              {e.authorName} · {relativeTime(e.time)} ·{" "}
              <button
                className="link mono"
                title="Show in graph"
                onClick={(ev) => {
                  ev.stopPropagation();
                  onSelectOid(e.oid);
                }}
              >
                {shortOid(e.oid)}
              </button>
              {e.oldPath && <span> · renamed from {e.oldPath}</span>}
            </div>
          </li>
        ))}
      </ul>
      <div className="history-diff">
        <Diff
          key={entry.oid}
          sessionId={sessionId}
          oid={entry.oid}
          path={entry.path}
          oldPath={entry.oldPath}
          layout={layout}
        />
      </div>
    </div>
  );
}

const BLAME_ROW_H = 20;

function BlameView(props: {
  sessionId: number;
  oid: string;
  path: string;
  onSelectOid: (oid: string) => void;
}) {
  const { sessionId, oid, path, onSelectOid } = props;
  const { data, error } = useAsync<Blame>(`${sessionId}:${oid}:${path}`, () =>
    commands.blame(sessionId, oid, path),
  );
  const scrollRef = useRef<HTMLDivElement>(null);
  const virt = useVirtualizer({
    count: data?.lines.length ?? 0,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => BLAME_ROW_H,
    overscan: 30,
  });
  if (error) return <p className="error">{error}</p>;

  return (
    <div className="blame" ref={scrollRef}>
      {!data && <p className="hint">Loading…</p>}
      {data && (
        <div style={{ height: virt.getTotalSize(), position: "relative" }}>
          {virt.getVirtualItems().map((item) => {
            const line = data.lines[item.index];
            const commit = data.commits[line.commit];
            const startsBlock =
              item.index === 0 || data.lines[item.index - 1].commit !== line.commit;
            return (
              <div
                key={item.index}
                className={`blame-row${startsBlock ? " block-start" : ""}`}
                style={{ transform: `translateY(${item.start}px)` }}
              >
                <span className="blame-gutter">
                  {startsBlock && (
                    <button
                      className="link"
                      title={commit.summary}
                      onClick={() => onSelectOid(commit.oid)}
                    >
                      <code>{shortOid(commit.oid)}</code> {commit.authorName} ·{" "}
                      {relativeTime(commit.time)}
                    </button>
                  )}
                </span>
                <span className="blame-num">{item.index + 1}</span>
                <span className="blame-text">{line.text}</span>
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}
