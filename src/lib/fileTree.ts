export interface FolderRow<T> {
  name: string;
  path: string;
  depth: number;
  open: boolean;
  files: T[];
}

export type FileRow<T> = FolderRow<T> | { file: T; depth: number };

interface Folder<T> {
  name: string;
  path: string;
  folders: Map<string, Folder<T>>;
  leaves: { name: string; file: T }[];
  files: T[];
}

const collator = new Intl.Collator("en", { sensitivity: "accent" });
function byName(a: { name: string }, b: { name: string }) {
  return collator.compare(a.name, b.name) || (a.name < b.name ? -1 : a.name > b.name ? 1 : 0);
}

export function buildFileTree<T extends { path: string }>(
  files: T[],
  collapsed: ReadonlySet<string>,
): FileRow<T>[] {
  const folder = (name: string, path: string): Folder<T> => ({
    name,
    path,
    folders: new Map(),
    leaves: [],
    files: [],
  });
  const root = folder("", "");
  for (const file of files) {
    const parts = file.path.split("/");
    const name = parts.pop() || parts.pop() + "/";
    let node = root;
    for (const part of parts) {
      let child = node.folders.get(part);
      if (!child) {
        child = folder(part, node.path ? node.path + "/" + part : part);
        node.folders.set(part, child);
      }
      child.files.push(file);
      node = child;
    }
    node.leaves.push({ name, file });
  }

  const rows: FileRow<T>[] = [];
  function visit(node: Folder<T>, depth: number) {
    for (let child of [...node.folders.values()].sort(byName)) {
      let name = child.name;
      while (!child.leaves.length && child.folders.size === 1) {
        child = child.folders.values().next().value!;
        name += "/" + child.name;
      }
      const open = !collapsed.has(child.path);
      rows.push({ name, path: child.path, depth, open, files: child.files });
      if (open) visit(child, depth + 1);
    }
    for (const { file } of node.leaves.sort(byName)) rows.push({ file, depth });
  }
  visit(root, 0);
  return rows;
}
