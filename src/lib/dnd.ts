import type { DragEvent } from "react";

/** Something dragged within the app: a branch or a commit. */
export type DragItem =
  | {
      kind: "branch";
      /** Short name, e.g. `feature` or `origin/feature`. */
      name: string;
      fullName: string;
      remote: boolean;
    }
  | { kind: "commit"; oid: string; summary: string };

/** Where it was dropped: a local branch or a remote. */
export type DropTarget = { kind: "branch"; name: string } | { kind: "remote"; name: string };

const MIME = "application/x-trellis";

export function startDrag(e: DragEvent, item: DragItem) {
  e.stopPropagation();
  e.dataTransfer.setData(MIME, JSON.stringify(item));
  e.dataTransfer.effectAllowed = "move";
}

/** Handlers that make an element accept app drags and highlight while hovered. */
export function dropHandlers(onDrop: (item: DragItem, x: number, y: number) => void) {
  const accepts = (e: DragEvent) => e.dataTransfer.types.includes(MIME);
  return {
    onDragOver: (e: DragEvent<HTMLElement>) => {
      if (!accepts(e)) return;
      e.preventDefault();
      e.dataTransfer.dropEffect = "move";
      e.currentTarget.classList.add("drop-hover");
    },
    onDragLeave: (e: DragEvent<HTMLElement>) => {
      if (!e.currentTarget.contains(e.relatedTarget as Node | null))
        e.currentTarget.classList.remove("drop-hover");
    },
    onDrop: (e: DragEvent<HTMLElement>) => {
      e.currentTarget.classList.remove("drop-hover");
      if (!accepts(e)) return;
      e.preventDefault();
      try {
        onDrop(JSON.parse(e.dataTransfer.getData(MIME)) as DragItem, e.clientX, e.clientY);
      } catch {
        // Not ours after all.
      }
    },
  };
}
