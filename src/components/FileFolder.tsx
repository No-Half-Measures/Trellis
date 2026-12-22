import { useMemo, useState, type ReactNode } from "react";
import { buildFileTree, type FileRow, type FolderRow } from "../lib/fileTree";
import type { MenuItem, MenuState } from "./ContextMenu";

export function useFileRows<T extends { path: string }>(
  files: T[],
  tree: boolean,
  filtering: boolean,
) {
  const [collapsed, setCollapsed] = useState(new Set<string>());
  const toggle = (path: string) => {
    if (filtering) return;
    const next = new Set(collapsed);
    if (!next.delete(path)) next.add(path);
    setCollapsed(next);
  };
  const rows = useMemo<FileRow<T>[]>(
    () =>
      tree
        ? buildFileTree(files, filtering ? new Set() : collapsed)
        : files.map((file) => ({ file, depth: 0 })),
    [files, tree, filtering, collapsed],
  );
  const rendered = useMemo(
    () => (tree ? rows.flatMap((row) => ("file" in row ? [row.file] : [])) : files),
    [files, tree, rows],
  );
  return { rows, rendered, toggle };
}

export function FileFolder({
  row,
  first,
  toggle,
  onMenu,
  items,
  children,
}: {
  row: FolderRow<unknown>;
  first: boolean;
  toggle: (path: string) => void;
  onMenu: (menu: MenuState) => void;
  items: () => MenuItem[];
  children?: ReactNode;
}) {
  return (
    <li
      title={row.path}
      style={{ paddingLeft: 14 + row.depth * 16 }}
      onClick={(e) => {
        e.currentTarget.querySelector("button")?.focus();
        toggle(row.path);
      }}
      onContextMenu={(e) => {
        e.preventDefault();
        onMenu({ x: e.clientX, y: e.clientY, items: items() });
      }}
    >
      <button className="row-button file-folder" tabIndex={first ? 0 : -1} aria-expanded={row.open}>
        <span className="chevron" aria-hidden>
          {row.open ? "\u25be" : "\u25b8"}
        </span>
        {row.name}
      </button>
      {children && (
        <span className="file-actions" onClick={(e) => e.stopPropagation()}>
          {children}
        </span>
      )}
    </li>
  );
}
