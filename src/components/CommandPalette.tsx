import { KeyboardEvent, useLayoutEffect, useMemo, useRef, useState } from "react";
import { flushSync } from "react-dom";
import type { PaletteItem } from "../lib/shortcuts";

/** Most matches shown at once; repositories can have thousands of branch actions. */
const MAX_SHOWN = 100;

/** Items containing every word of `query`, best label matches first. */
function search(items: { item: PaletteItem; label: string; text: string }[], query: string) {
  const q = query.trim().toLowerCase();
  const words = q.split(/\s+/);
  const rank = (label: string) => (label.startsWith(q) ? 0 : label.includes(q) ? 1 : 2);
  return items
    .filter(({ text }) => words.every((w) => text.includes(w)))
    .map((i) => ({ item: i.item, rank: rank(i.label) }))
    .sort((a, b) => a.rank - b.rank)
    .map((i) => i.item);
}

export function CommandPalette({ items, onClose }: { items: PaletteItem[]; onClose: () => void }) {
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const input = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLUListElement>(null);

  // Focus returns to where it was before a command moves it elsewhere.
  useLayoutEffect(() => {
    const previous = document.activeElement;
    input.current?.focus();
    return () => {
      if (previous instanceof HTMLElement) previous.focus();
    };
  }, []);

  useLayoutEffect(() => {
    list.current?.querySelector("[aria-selected=true]")?.scrollIntoView({ block: "nearest" });
  }, [active, query]);

  const indexed = useMemo(
    () =>
      items.map((item) => ({
        item,
        label: item.label.toLowerCase(),
        // Also without spaces, so "checkout" finds "Check out".
        text: `${item.group} ${item.label} ${item.label.replace(/\s+/g, "")}`.toLowerCase(),
      })),
    [items],
  );
  const matches = useMemo(() => search(indexed, query), [indexed, query]);
  const shown = matches.slice(0, MAX_SHOWN);

  const choose = (item: PaletteItem | undefined) => {
    if (!item) return;
    flushSync(onClose);
    item.run();
  };

  const onKey = (e: KeyboardEvent) => {
    if (e.nativeEvent.isComposing) return;
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const step = e.key === "ArrowDown" ? 1 : -1;
      if (shown.length > 0) setActive((active + step + shown.length) % shown.length);
    } else if (e.key === "Enter") {
      e.preventDefault();
      e.stopPropagation();
      choose(shown[active]);
    } else if (e.key === "Escape") {
      e.stopPropagation();
      onClose();
    }
  };

  return (
    <div className="modal-backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="modal palette" role="dialog" aria-label="Command palette">
        <input
          ref={input}
          role="combobox"
          aria-expanded
          aria-controls="palette-list"
          aria-activedescendant={shown[active] ? `palette-${active}` : undefined}
          aria-label="Search commands"
          placeholder="Search commands, branches, tags and files"
          spellCheck={false}
          value={query}
          onChange={(e) => {
            setQuery(e.currentTarget.value);
            setActive(0);
          }}
          onKeyDown={onKey}
        />
        <ul id="palette-list" role="listbox" ref={list} onMouseDown={(e) => e.preventDefault()}>
          {shown.map((item, i) => (
            <li
              key={i}
              id={`palette-${i}`}
              role="option"
              aria-selected={i === active}
              onMouseMove={() => setActive(i)}
              onClick={() => choose(item)}
            >
              <span className="palette-label">{item.label}</span>
              <span className="palette-group muted">{item.group}</span>
              {item.keys && <kbd>{item.keys}</kbd>}
            </li>
          ))}
        </ul>
        {shown.length === 0 && <p className="muted">No matching commands.</p>}
        {matches.length > MAX_SHOWN && (
          <p className="muted small">
            Showing {MAX_SHOWN} of {matches.length}. Type more to narrow it down.
          </p>
        )}
      </div>
    </div>
  );
}
