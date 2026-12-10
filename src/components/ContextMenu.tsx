import { useEffect, useLayoutEffect, useRef } from "react";
import type { CommandId } from "../lib/shortcuts";

export type MenuItem =
  | {
      label: string;
      onSelect: () => void;
      danger?: boolean;
      disabled?: boolean;
      /** The command this item runs, if it can have a shortcut. */
      command?: CommandId;
    }
  | "separator";

export interface MenuState {
  x: number;
  y: number;
  items: MenuItem[];
}

/** A right-click menu at viewport position (x, y); closes on any outside action. */
export function ContextMenu({ menu, onClose }: { menu: MenuState; onClose: () => void }) {
  const ref = useRef<HTMLDivElement>(null);

  // Give the focus back, unless a click has already moved it.
  useLayoutEffect(() => {
    const el = ref.current;
    const previous = document.activeElement;
    return () => {
      const inMenu =
        document.activeElement === document.body || el?.contains(document.activeElement);
      if (inMenu && previous instanceof HTMLElement) previous.focus();
    };
  }, []);

  // Keep the menu inside the window.
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const { width, height } = el.getBoundingClientRect();
    el.style.left = `${Math.max(4, Math.min(menu.x, window.innerWidth - width - 4))}px`;
    el.style.top = `${Math.max(4, Math.min(menu.y, window.innerHeight - height - 4))}px`;
    el.querySelector<HTMLButtonElement>("button:not(:disabled)")?.focus();
  }, [menu]);

  useEffect(() => {
    const close = (e: Event) => {
      if (e instanceof MouseEvent && ref.current?.contains(e.target as Node)) return;
      onClose();
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" || e.key === "Tab") {
        e.preventDefault();
        onClose();
      }
      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        const buttons = [...(ref.current?.querySelectorAll("button:not(:disabled)") ?? [])];
        const i = buttons.indexOf(document.activeElement as Element);
        const next = (i + (e.key === "ArrowDown" ? 1 : -1) + buttons.length) % buttons.length;
        (buttons[next] as HTMLButtonElement | undefined)?.focus();
      }
    };
    window.addEventListener("mousedown", close);
    window.addEventListener("blur", close);
    window.addEventListener("resize", close);
    window.addEventListener("wheel", close, { passive: true });
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("mousedown", close);
      window.removeEventListener("blur", close);
      window.removeEventListener("resize", close);
      window.removeEventListener("wheel", close);
      window.removeEventListener("keydown", onKey);
    };
  }, [onClose]);

  return (
    <div className="context-menu" ref={ref} style={{ left: menu.x, top: menu.y }} role="menu">
      {menu.items.map((item, i) =>
        item === "separator" ? (
          <hr key={i} />
        ) : (
          <button
            key={i}
            role="menuitem"
            className={item.danger ? "danger" : undefined}
            disabled={item.disabled}
            onClick={() => {
              onClose();
              item.onSelect();
            }}
          >
            {item.label}
          </button>
        ),
      )}
    </div>
  );
}
