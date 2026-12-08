import { useVirtualizer } from "@tanstack/react-virtual";
import { KeyboardEvent, PointerEvent, useEffect, useLayoutEffect, useRef, useState } from "react";
import { commands } from "../bindings";
import { initials, laneColor, personColor, relativeTime, shortOid } from "../lib/format";
import type { GraphRow, GraphSummary, RefLabel } from "../lib/types";

const ROW_H = 28;
const LANE_W = 16;
const PAGE = 200;
const REFS_W = 170;
const HEADER_H = 26;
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
  onSelect: (row: GraphRow) => void;
  /** Rows matching the current search; others are dimmed. */
  highlight: Set<number> | null;
  /** Scroll request; `n` changes to repeat a request for the same row. */
  scrollTo: { row: number; n: number } | null;
}

export function Graph({ sessionId, summary, selectedRow, onSelect, highlight, scrollTo }: Props) {
  const scrollRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const requested = useRef(new Set<number>());
  const [pages, setPages] = useState(() => new Map<number, GraphRow[]>());
  const [viewH, setViewH] = useState(0);
  const [userW, setUserW] = useState(loadGraphWidth);
  const total = summary.totalRows;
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
    count: total,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => ROW_H,
    overscan: 20,
    // Keep rows scrolled into view clear of the sticky header.
    scrollPaddingStart: HEADER_H,
  });
  const items = virt.getVirtualItems();
  const first = items[0]?.index ?? 0;
  const last = items[items.length - 1]?.index ?? -1;
  const rowAt = (i: number) => pages.get(Math.floor(i / PAGE))?.[i % PAGE];

  useEffect(() => {
    for (let p = Math.floor(first / PAGE); p <= Math.floor(last / PAGE); p++) {
      if (requested.current.has(p)) continue;
      requested.current.add(p);
      commands.graphRows(sessionId, p * PAGE, PAGE).then(
        (rows) => setPages((m) => new Map(m).set(p, rows)),
        () => requested.current.delete(p),
      );
    }
  }, [first, last, sessionId]);

  useEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setViewH(Math.max(0, el.clientHeight - HEADER_H)));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  useEffect(() => {
    if (scrollTo) virt.scrollToIndex(scrollTo.row, { align: "center" });
  }, [scrollTo, virt]);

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

    for (const item of items) {
      const row = rowAt(item.index);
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
      if (item.index === selectedRow) {
        ctx.strokeStyle = color;
        ctx.beginPath();
        ctx.arc(nx, mid, 9, 0, Math.PI * 2);
        ctx.stroke();
      }
    }
  });

  function onKeyDown(e: KeyboardEvent) {
    const step: Record<string, number> = {
      ArrowDown: 1,
      ArrowUp: -1,
      PageDown: 20,
      PageUp: -20,
    };
    let next: number | null = null;
    if (e.key in step) next = (selectedRow ?? -1) + step[e.key];
    else if (e.key === "Home") next = 0;
    else if (e.key === "End") next = total - 1;
    if (next === null) return;
    e.preventDefault();
    next = Math.max(0, Math.min(total - 1, next));
    virt.scrollToIndex(next, { align: "auto" });
    const row = rowAt(next);
    if (row) onSelect(row);
  }

  return (
    <div className="graph">
      <div className="graph-scroll" ref={scrollRef} tabIndex={0} onKeyDown={onKeyDown}>
        {/* Inside the scroller so its columns line up with the rows despite the scrollbar. */}
        <div
          className="graph-header"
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
            const row = rowAt(item.index);
            const dim = highlight !== null && !highlight.has(item.index);
            return (
              <div
                key={item.index}
                className={`graph-row${item.index === selectedRow ? " selected" : ""}${dim ? " dim" : ""}`}
                style={{
                  transform: `translateY(${item.start}px)`,
                  gridTemplateColumns: columns(graphW),
                }}
                onClick={() => row && onSelect(row)}
              >
                {row ? <RowCells row={row} /> : <span className="loading-row">…</span>}
              </div>
            );
          })}
        </div>
      </div>
    </div>
  );
}

const columns = (graphW: number) => `${REFS_W}px ${graphW}px minmax(120px, 1fr) 130px 76px 64px`;

function RowCells({ row }: { row: GraphRow }) {
  return (
    <>
      <span className="row-refs">
        <RefBadges refs={row.refs} color={laneColor(row.color)} />
      </span>
      <span />
      <span className="row-message" title={row.summary}>
        {row.summary}
      </span>
      <span className="row-author" title={`${row.authorName} <${row.authorEmail}>`}>
        <span className="avatar" style={{ background: personColor(row.authorEmail) }}>
          {initials(row.authorName)}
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
        style={{ borderColor: color, background: `color-mix(in srgb, ${color} 18%, transparent)` }}
      >
        <span className="ref-icon">{REF_ICONS[main.kind]}</span>
        {main.name}
      </span>
      {rest.length > 0 && <span className="ref-more">+{rest.length}</span>}
    </span>
  );
}
