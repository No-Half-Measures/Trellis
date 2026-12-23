import { useVirtualizer } from "@tanstack/react-virtual";
import {
  KeyboardEvent,
  PointerEvent,
  useEffect,
  useEffectEvent,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { commands } from "../bindings";
import { initials, laneColor, personColor, relativeTime, shortOid } from "../lib/format";
import { dropHandlers, startDrag, type DragItem, type DropTarget } from "../lib/dnd";
import { remoteName } from "../lib/repoActions";
import type { CommitStatus, GraphRow, GraphSummary, RefLabel } from "../lib/types";
import { useDark } from "../lib/useDark";
import { AiToolLogo, aiToolLabel } from "./AiToolLogo";
import { STATE_TEXT, StatusBadge } from "./StatusBadge";
import { ToolbarIcon } from "./ToolbarIcon";

const ROW_H = 28;
const LANE_W = 16;
const PAGE = 200;
const REFS_W = 170;
const HEADER_H = 26;
/** How long scrolling must rest before the rows in view are reported. */
const VISIBLE_MS = 400;
const MAX_GRAPH_W = 12 * LANE_W;

/** The user's graph column width, or `null` to size it to the graph. */
function loadGraphWidth(): number | null {
  try {
    const w = Number(localStorage.getItem("graphWidth"));
    return w > 0 ? w : null;
  } catch {
    return null;
  }
}

function saveGraphWidth(width: number | null) {
  try {
    if (width === null) localStorage.removeItem("graphWidth");
    else localStorage.setItem("graphWidth", String(width));
  } catch {
    // Preferences are optional.
  }
}

interface Props {
  sessionId: number;
  summary: GraphSummary;
  selectedRow: number | null;
  ends?: (string | null)[];
  range: ReadonlySet<string>;
  onSelect: (row: GraphRow, mode?: "compare" | "range") => void;
  /** Rows matching the current search; others are dimmed. */
  highlight: Set<number> | null;
  /** Scroll request; `n` changes to repeat a request for the same row. */
  scrollTo: { row: number; n: number } | null;
  /** Uncommitted changes, shown as a row above everything; `null` when clean. */
  wip: { changes: number } | null;
  wipSelected: boolean;
  onSelectWip: (compare?: boolean) => void;
  /** Right-click on a commit row, at viewport position (x, y). */
  onRowMenu: (row: GraphRow, x: number, y: number) => void;
  /** A branch or commit was dropped on a row's local branch. */
  onDrop: (item: DragItem, target: DropTarget, x: number, y: number) => void;
  /** CI results by commit. */
  statuses: Map<string, CommitStatus>;
  onOpenStatus: (url: string) => void;
  /** The commits in view, separated by spaces. Must be a stable function. */
  onVisible: (oids: string) => void;
}

export function Graph(props: Props) {
  const { sessionId, selectedRow, onSelect, highlight, scrollTo } = props;
  const { wip, wipSelected, onSelectWip, onRowMenu, onDrop } = props;
  const { ends } = props;
  const markWip = wipSelected && (!ends || ends.includes(null));
  const markSelected = (row: GraphRow) =>
    row.row === selectedRow && (!ends || ends.includes(row.oid));
  const { statuses, onOpenStatus, onVisible } = props;
  const scrollRef = useRef<HTMLDivElement>(null);
  const listId = useId();
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const requested = useRef(new Set<number>());
  /** The graph on screen: the previous one until a new one's rows in view are loaded. */
  const [shown, setShown] = useState(() => ({
    summary: props.summary,
    pages: new Map<number, GraphRow[]>(),
  }));
  const { summary, pages } = shown;
  const [viewH, setViewH] = useState(0);
  const [userW, setUserW] = useState(loadGraphWidth);
  const total = summary.totalRows;
  // Redraws the canvas in the new colors.
  useDark();
  /** List index of graph row 0; the WIP row, when shown, takes index 0. */
  const off = wip ? 1 : 0;
  const graphW = userW ?? Math.min(Math.max(summary.maxCols + 1, 3) * LANE_W, MAX_GRAPH_W);

  /** Drag the Graph header's right edge to resize the column. */
  const startResize = (e: PointerEvent<HTMLSpanElement>) => {
    const startX = e.clientX;
    const startW = graphW;
    const target = e.currentTarget;
    target.setPointerCapture(e.pointerId);
    let latest = startW;
    const move = (ev: globalThis.PointerEvent) => {
      latest = Math.round(
        Math.min(Math.max(startW + ev.clientX - startX, 3 * LANE_W), 60 * LANE_W),
      );
      setUserW(latest);
    };
    const up = () => {
      target.removeEventListener("pointermove", move);
      target.removeEventListener("pointerup", up);
      saveGraphWidth(latest);
    };
    target.addEventListener("pointermove", move);
    target.addEventListener("pointerup", up);
  };

  const virt = useVirtualizer({
    count: total + off,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => ROW_H,
    overscan: 20,
    // Keep rows scrolled into view clear of the sticky header.
    scrollPaddingStart: HEADER_H,
  });
  const items = virt.getVirtualItems();
  const first = Math.max(0, (items[0]?.index ?? 0) - off);
  const last = (items[items.length - 1]?.index ?? -1) - off;
  const rowAt = (i: number) => (i < 0 ? undefined : pages.get(Math.floor(i / PAGE))?.[i % PAGE]);

  useEffect(() => {
    for (let p = Math.floor(first / PAGE); p <= Math.floor(last / PAGE); p++) {
      const asked = requested.current;
      if (asked.has(p)) continue;
      asked.add(p);
      commands.graphRows(sessionId, p * PAGE, PAGE).then(
        (rows) =>
          setShown((s) =>
            s.summary === summary ? { summary, pages: new Map(s.pages).set(p, rows) } : s,
          ),
        () => asked.delete(p),
      );
    }
  }, [first, last, sessionId, summary]);

  const replace = useEffectEvent(async (next: GraphSummary, isLive: () => boolean) => {
    if (next === summary) return;
    const lastPage = Math.floor(Math.max(0, next.totalRows - 1) / PAGE);
    const from = Math.min(Math.floor(first / PAGE), lastPage);
    const to = Math.min(Math.floor(Math.max(first, last) / PAGE), lastPage);
    const wanted = Array.from({ length: to - from + 1 }, (_, i) => from + i);
    const loaded = await Promise.all(
      wanted.map(async (p) => [p, await commands.graphRows(sessionId, p * PAGE, PAGE)] as const),
    ).catch(() => []);
    if (!isLive()) return;
    requested.current = new Set(loaded.map(([p]) => p));
    setShown({ summary: next, pages: new Map(loaded) });
  });
  useEffect(() => {
    let live = true;
    void replace(props.summary, () => live);
    return () => {
      live = false;
    };
  }, [props.summary]);

  const visible = items
    .map((item) => rowAt(item.index - off))
    .filter((row) => row && !row.isStash)
    .map((row) => row!.oid)
    .join(" ");
  useEffect(() => {
    const timer = setTimeout(() => onVisible(visible), VISIBLE_MS);
    return () => clearTimeout(timer);
  }, [visible, onVisible]);

  useEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setViewH(Math.max(0, el.clientHeight - HEADER_H)));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const scrolled = useRef<typeof scrollTo>(null);
  useEffect(() => {
    // Only once per request: the WIP row coming or going must not scroll back.
    if (!scrollTo || scrolled.current === scrollTo) return;
    scrolled.current = scrollTo;
    virt.scrollToIndex(scrollTo.row + off, { align: "center" });
  }, [scrollTo, virt, off]);

  const scrollOffset = virt.scrollOffset ?? 0;
  useLayoutEffect(() => {
    const canvas = canvasRef.current;
    const ctx = canvas?.getContext("2d");
    if (!canvas || !ctx) return;
    const dpr = window.devicePixelRatio || 1;
    canvas.width = graphW * dpr;
    canvas.height = viewH * dpr;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, graphW, viewH);
    ctx.lineWidth = 2;
    const bg = getComputedStyle(canvas).getPropertyValue("--panel").trim() || "#fff";
    // Lanes beyond the column's width are pinned to its right edge.
    const visible = Math.max(1, Math.floor((graphW - 4) / LANE_W));
    const x = (col: number) => Math.min(col, visible - 1) * LANE_W + LANE_W / 2 + 2;

    const head = summary.headRow === null ? undefined : rowAt(summary.headRow);
    if (wip) {
      // Dashed node joined to HEAD by a dashed line.
      const col = head?.col ?? 0;
      const color = laneColor(head?.color ?? 0);
      const wx = x(col);
      const wy = ROW_H / 2 - scrollOffset;
      ctx.strokeStyle = color;
      ctx.setLineDash([3, 3]);
      if (head && summary.headRow !== null) {
        ctx.beginPath();
        ctx.moveTo(wx, wy);
        ctx.lineTo(wx, (summary.headRow + off) * ROW_H + ROW_H / 2 - scrollOffset);
        ctx.stroke();
      }
      ctx.fillStyle = bg;
      ctx.beginPath();
      ctx.arc(wx, wy, 6, 0, Math.PI * 2);
      ctx.fill();
      ctx.stroke();
      ctx.setLineDash([]);
      if (markWip) {
        ctx.beginPath();
        ctx.arc(wx, wy, 9, 0, Math.PI * 2);
        ctx.stroke();
      }
    }

    for (const item of items) {
      const row = rowAt(item.index - off);
      if (!row) continue;
      const y = item.start - scrollOffset;
      const mid = y + ROW_H / 2;
      const nx = x(row.col);
      for (const [col, color] of row.passes) {
        ctx.strokeStyle = laneColor(color);
        ctx.beginPath();
        ctx.moveTo(x(col), y);
        ctx.lineTo(x(col), y + ROW_H);
        ctx.stroke();
      }
      for (const e of row.edges) {
        ctx.strokeStyle = laneColor(e.color);
        ctx.beginPath();
        const ex = x(e.col);
        if (e.incoming) {
          ctx.moveTo(ex, y);
          ctx.quadraticCurveTo(ex, mid, nx, mid);
        } else {
          ctx.moveTo(nx, mid);
          ctx.quadraticCurveTo(ex, mid, ex, y + ROW_H);
        }
        ctx.stroke();
      }
      const color = laneColor(row.color);
      ctx.fillStyle = color;
      ctx.strokeStyle = bg;
      if (row.isStash) {
        ctx.strokeStyle = color;
        ctx.setLineDash([2, 2]);
        ctx.strokeRect(nx - 5, mid - 5, 10, 10);
        ctx.setLineDash([]);
      } else if (row.col >= visible) {
        // Hollow: the node's real lane is off the edge.
        ctx.strokeStyle = color;
        ctx.fillStyle = bg;
        ctx.beginPath();
        ctx.arc(nx, mid, 5, 0, Math.PI * 2);
        ctx.fill();
        ctx.stroke();
      } else {
        ctx.beginPath();
        ctx.arc(nx, mid, row.parentCount > 1 ? 4 : 6, 0, Math.PI * 2);
        ctx.fill();
        ctx.stroke();
      }
      if (markSelected(row)) {
        ctx.strokeStyle = color;
        ctx.beginPath();
        ctx.arc(nx, mid, 9, 0, Math.PI * 2);
        ctx.stroke();
      }
    }
  });

  function onKeyDown(e: KeyboardEvent) {
    if (
      (e.key === "PageUp" || e.key === "PageDown") &&
      (e.ctrlKey || e.shiftKey || e.altKey || e.metaKey)
    )
      return;
    const step: Record<string, number> = {
      ArrowDown: 1,
      ArrowUp: -1,
      PageDown: 20,
      PageUp: -20,
    };
    // Work in list indices, where the WIP row (if any) is 0.
    const current = wipSelected && wip ? 0 : selectedRow === null ? -1 : selectedRow + off;
    let next: number | null = null;
    if (e.key in step) next = current + step[e.key];
    else if (e.key === "Home") next = 0;
    else if (e.key === "End") next = total + off - 1;
    if (next === null) return;
    e.preventDefault();
    next = Math.max(0, Math.min(total + off - 1, next));
    virt.scrollToIndex(next, { align: "auto" });
    if (next < off) {
      onSelectWip();
      return;
    }
    const row = rowAt(next - off);
    if (row) onSelect(row);
  }

  return (
    <div className="graph">
      <div
        className="graph-scroll"
        ref={scrollRef}
        tabIndex={0}
        role="listbox"
        aria-multiselectable="true"
        aria-label="Commits"
        aria-activedescendant={
          wip && wipSelected
            ? `${listId}-wip`
            : selectedRow !== null
              ? `${listId}-${selectedRow}`
              : undefined
        }
        onKeyDown={onKeyDown}
        onContextMenu={(e) => {
          // The menu key: the event goes to the focused list, not to a row.
          const row = selectedRow === null || wipSelected ? undefined : rowAt(selectedRow);
          if (e.target !== e.currentTarget || e.button === 2 || !row) return;
          e.preventDefault();
          const box = document.getElementById(`${listId}-${row.row}`)?.getBoundingClientRect();
          onRowMenu(row, (box?.left ?? e.clientX) + REFS_W, box?.bottom ?? e.clientY);
        }}
      >
        {/* Inside the scroller so its columns line up with the rows despite the scrollbar. */}
        <div
          className="graph-header"
          aria-hidden
          style={{ gridTemplateColumns: columns(graphW), height: HEADER_H }}
        >
          <span>Branch / Tag</span>
          <span className="graph-col-head">
            Graph
            <span
              className="col-resize"
              title="Drag to resize; double-click to fit"
              onPointerDown={startResize}
              onDoubleClick={() => {
                setUserW(null);
                saveGraphWidth(null);
              }}
            />
          </span>
          <span>Commit message</span>
          <span />
          <span>Author</span>
          <span>Date</span>
          <span>SHA</span>
        </div>
        <canvas
          ref={canvasRef}
          className="graph-canvas"
          style={{ width: graphW, height: viewH, marginLeft: REFS_W }}
        />
        <div style={{ height: virt.getTotalSize(), marginTop: -viewH, position: "relative" }}>
          {items.map((item) => {
            if (item.index < off) {
              const compared = !wipSelected && ends?.includes(null);
              return (
                <div
                  key="wip"
                  id={`${listId}-wip`}
                  role="option"
                  aria-selected={wipSelected}
                  aria-description={compared ? "Compared" : undefined}
                  className={`graph-row wip-row${markWip ? " selected" : compared ? " compared" : ""}`}
                  style={{
                    transform: `translateY(${item.start}px)`,
                    gridTemplateColumns: columns(graphW),
                  }}
                  onClick={(e) => onSelectWip(e.ctrlKey || e.metaKey)}
                >
                  <span />
                  <span />
                  <span className="row-message">
                    {"// WIP"}
                    <span className="muted">
                      {" "}
                      · {wip?.changes} change{wip?.changes === 1 ? "" : "s"}
                    </span>
                  </span>
                </div>
              );
            }
            const index = item.index - off;
            const row = rowAt(index);
            const inRange = row && props.range.has(row.oid);
            const compared = row && index !== selectedRow && ends?.includes(row.oid);
            const dim = highlight !== null && !highlight.has(index);
            const local = row?.refs.filter((r) => r.kind === "local") ?? [];
            const target = local.find((r) => r.isHead) ?? local[0];
            return (
              <div
                key={item.index}
                id={`${listId}-${index}`}
                role="option"
                aria-selected={index === selectedRow || !!inRange}
                aria-description={compared ? "Compared" : undefined}
                aria-setsize={total + off}
                aria-posinset={item.index + 1}
                aria-label={row && rowLabel(row, statuses.get(row.oid))}
                draggable={row !== undefined}
                onDragStart={(e) =>
                  row && startDrag(e, { kind: "commit", oid: row.oid, summary: row.summary })
                }
                {...(target
                  ? dropHandlers((drag, x, y) =>
                      onDrop(drag, { kind: "branch", name: target.name }, x, y),
                    )
                  : {})}
                className={`graph-row${row && markSelected(row) ? " selected" : compared || inRange ? " compared" : ""}${dim ? " dim" : ""}`}
                style={{
                  transform: `translateY(${item.start}px)`,
                  gridTemplateColumns: columns(graphW),
                }}
                onMouseDown={(e) => {
                  if (e.shiftKey) e.preventDefault();
                }}
                onClick={(e) =>
                  row &&
                  onSelect(
                    row,
                    e.ctrlKey || e.metaKey ? "compare" : e.shiftKey ? "range" : undefined,
                  )
                }
                onContextMenu={(e) => {
                  if (!row) return;
                  e.preventDefault();
                  if (!inRange) onSelect(row);
                  onRowMenu(row, e.clientX, e.clientY);
                }}
              >
                {row ? (
                  <RowCells row={row} status={statuses.get(row.oid)} onOpenStatus={onOpenStatus} />
                ) : (
                  <span className="loading-row">…</span>
                )}
              </div>
            );
          })}
        </div>
      </div>
    </div>
  );
}

const columns = (graphW: number) =>
  `${REFS_W}px ${graphW}px minmax(120px, 1fr) 18px minmax(28px, 130px) minmax(50px, 76px) minmax(0, 64px)`;

const coAuthorLabel = (row: GraphRow) =>
  row.aiTools.length ? `co-authored with ${row.aiTools.map(aiToolLabel).join(", ")}` : "";

/** What a screen reader says for a commit. */
const rowLabel = (row: GraphRow, status: CommitStatus | undefined) =>
  [
    row.summary,
    row.refs.map((r) => r.name).join(", "),
    row.authorName,
    coAuthorLabel(row),
    relativeTime(row.time),
    status && STATE_TEXT[status.state],
  ]
    .filter(Boolean)
    .join(", ");

interface RowCellsProps {
  row: GraphRow;
  status: CommitStatus | undefined;
  onOpenStatus: (url: string) => void;
}

function RowCells({ row, status, onOpenStatus }: RowCellsProps) {
  const coAuthors = coAuthorLabel(row);
  const author = `${row.authorName} <${row.authorEmail}>`;
  return (
    <>
      <span className="row-refs">
        <RefBadges refs={row.refs} color={laneColor(row.color)} />
      </span>
      <span />
      <span
        className="row-message"
        title={coAuthors ? `${row.summary}\n${coAuthors}` : row.summary}
      >
        {row.parentCount > 1 && (
          <span className="merge-mark" role="img" aria-label="Merge commit" title="Merge commit">
            <ToolbarIcon name="merge" />
          </span>
        )}
        {row.summary}
      </span>
      <span>
        <StatusBadge status={status} onOpen={onOpenStatus} />
      </span>
      <span className="row-author" title={coAuthors ? `${author}\n${coAuthors}` : author}>
        <span className="avatar" style={{ background: personColor(row.authorEmail) }}>
          {initials(row.authorName)}
          {row.aiTools[0] && <AiToolLogo tool={row.aiTools[0]} size={11} />}
        </span>
        {row.authorName}
      </span>
      <span className="row-date" title={new Date(row.time * 1000).toLocaleString()}>
        {relativeTime(row.time)}
      </span>
      <code className="row-sha">{shortOid(row.oid)}</code>
    </>
  );
}

const REF_ICONS: Record<RefLabel["kind"], string> = {
  head: "◆",
  local: "⎇",
  remote: "☁",
  tag: "🏷",
  stash: "≡",
};

function RefBadges({ refs, color }: { refs: RefLabel[]; color: string }) {
  if (refs.length === 0) return null;
  // Show the checked-out branch first, then locals, then the rest.
  const order: RefLabel["kind"][] = ["head", "local", "remote", "tag", "stash"];
  const sorted = [...refs].sort(
    (a, b) => Number(b.isHead) - Number(a.isHead) || order.indexOf(a.kind) - order.indexOf(b.kind),
  );
  const [main, ...rest] = sorted;
  return (
    <span className="ref-badges" title={sorted.map((r) => r.name).join("\n")}>
      <span
        className={`ref-badge${main.isHead ? " head" : ""}`}
        draggable={main.kind === "local" || main.kind === "remote"}
        onDragStart={(e) =>
          startDrag(e, {
            kind: "branch",
            name: main.kind === "remote" ? remoteName(main.fullName) : main.name,
            fullName: main.fullName,
            remote: main.kind === "remote",
          })
        }
        style={{ borderColor: color, background: `color-mix(in srgb, ${color} 18%, transparent)` }}
      >
        <span className="ref-icon">{REF_ICONS[main.kind]}</span>
        {main.name}
      </span>
      {rest.length > 0 && <span className="ref-more">+{rest.length}</span>}
    </span>
  );
}
