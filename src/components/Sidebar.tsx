import { useState } from "react";
import type { BranchRef, GraphOptions, RefList, StashAction, StashRef } from "../lib/types";

interface Props {
  refs: RefList;
  options: GraphOptions;
  onOptions: (options: GraphOptions) => void;
  /** Select the commit `oid` in the graph. */
  onJump: (oid: string) => void;
  onStash: (stash: StashRef, action: StashAction) => void;
  busy: boolean;
}

interface TreeNode {
  name: string;
  path: string;
  item?: BranchRef;
  children: TreeNode[];
}

/** Groups `a/b/c` style names into folders. */
function buildTree(items: BranchRef[]): TreeNode[] {
  const root: TreeNode = { name: "", path: "", children: [] };
  for (const item of items) {
    const parts = item.name.split("/");
    let node = root;
    parts.forEach((part, i) => {
      const path = parts.slice(0, i + 1).join("/");
      const leaf = i === parts.length - 1;
      let child = leaf ? undefined : node.children.find((c) => c.path === path && !c.item);
      if (!child) {
        child = { name: part, path, children: [], item: leaf ? item : undefined };
        node.children.push(child);
      }
      node = child;
    });
  }
  return root.children;
}

export function Sidebar({ refs, options, onOptions, onJump, onStash, busy }: Props) {
  const [filter, setFilter] = useState("");
  const [closed, setClosed] = useState(() => new Set<string>());
  const f = filter.toLowerCase();
  const match = (r: BranchRef) => r.name.toLowerCase().includes(f);

  const toggle = (key: string) =>
    setClosed((s) => {
      const next = new Set(s);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });

  const toggleIn = (list: string[], name: string) =>
    list.includes(name) ? list.filter((n) => n !== name) : [...list, name];

  const renderTree = (nodes: TreeNode[], section: string, depth: number) =>
    nodes.map((node) => {
      const key = `${section}:${node.path}`;
      if (!node.item) {
        const open = f !== "" || !closed.has(key);
        return (
          <div key={key}>
            <button
              className="tree-folder"
              style={{ paddingLeft: 8 + depth * 12 }}
              onClick={() => toggle(key)}
            >
              <span className="chevron">{open ? "▾" : "▸"}</span>
              {node.name}
            </button>
            {open && renderTree(node.children, section, depth + 1)}
          </div>
        );
      }
      const r = node.item;
      const hidden = options.hiddenRefs.includes(r.fullName);
      const solo = options.soloRefs.includes(r.fullName);
      const head = section === "local" && r.name === refs.headBranch;
      return (
        <div
          key={key}
          className={`tree-item${hidden ? " hidden-ref" : ""}${solo ? " solo-ref" : ""}${head ? " head" : ""}`}
          style={{ paddingLeft: 20 + depth * 12 }}
          onClick={() => onJump(r.target)}
          title={r.fullName}
        >
          <span className="tree-name">
            {head && <span className="head-mark">✓ </span>}
            {node.name}
          </span>
          <span className="tree-actions">
            <button
              title={hidden ? "Show in graph" : "Hide from graph"}
              aria-pressed={hidden}
              onClick={(e) => {
                e.stopPropagation();
                onOptions({ ...options, hiddenRefs: toggleIn(options.hiddenRefs, r.fullName) });
              }}
            >
              {hidden ? "◌" : "◉"}
            </button>
            <button
              title={solo ? "Stop soloing" : "Solo: show only soloed refs"}
              aria-pressed={solo}
              onClick={(e) => {
                e.stopPropagation();
                onOptions({ ...options, soloRefs: toggleIn(options.soloRefs, r.fullName) });
              }}
            >
              S
            </button>
          </span>
        </div>
      );
    });

  const remotesByName = new Map<string, BranchRef[]>();
  for (const r of refs.remote.filter(match)) {
    const remote = r.name.split("/")[0];
    remotesByName.set(remote, [
      ...(remotesByName.get(remote) ?? []),
      { ...r, name: r.name.slice(remote.length + 1) },
    ]);
  }
  const stashes = refs.stashes.filter((s) => s.message.toLowerCase().includes(f));

  const section = (key: string, title: string, count: number, body: React.ReactNode) => {
    const open = !closed.has(key);
    return (
      <section className="side-section">
        <button className="side-title" onClick={() => toggle(key)}>
          <span className="chevron">{open ? "▾" : "▸"}</span>
          {title}
          <span className="count">{count}</span>
        </button>
        {open && body}
      </section>
    );
  };

  return (
    <aside className="sidebar">
      <input
        className="side-filter"
        placeholder="Filter refs"
        value={filter}
        onChange={(e) => setFilter(e.currentTarget.value)}
      />
      <div className="side-scroll">
        {section(
          "local",
          "Local",
          refs.local.length,
          renderTree(buildTree(refs.local.filter(match)), "local", 0),
        )}
        {section(
          "remote",
          "Remote",
          refs.remote.length,
          [...remotesByName].map(([remote, items]) => (
            <div key={remote}>
              <div className="tree-folder static">☁ {remote}</div>
              {renderTree(buildTree(items), `remote/${remote}`, 1)}
            </div>
          )),
        )}
        {section(
          "tags",
          "Tags",
          refs.tags.length,
          renderTree(buildTree(refs.tags.filter(match)), "tags", 0),
        )}
        {section(
          "stashes",
          "Stashes",
          refs.stashes.length,
          stashes.map((s) => (
            <div
              key={s.oid}
              className="tree-item"
              style={{ paddingLeft: 20 }}
              onClick={() => onJump(s.oid)}
              title={s.message}
            >
              <span className="tree-name">{s.message}</span>
              <span className="tree-actions" onClick={(e) => e.stopPropagation()}>
                {(["apply", "pop", "drop"] as const).map((action) => (
                  <button
                    key={action}
                    disabled={busy}
                    title={`${action[0].toUpperCase()}${action.slice(1)} stash@{${s.index}}`}
                    onClick={() => onStash(s, action)}
                  >
                    {action === "apply" ? "Apply" : action === "pop" ? "Pop" : "Drop"}
                  </button>
                ))}
              </span>
            </div>
          )),
        )}
      </div>
    </aside>
  );
}
