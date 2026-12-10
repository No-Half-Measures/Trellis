import type { KeyboardEvent } from "react";

/**
 * Moves the focus between the elements matching `selector` inside a list with
 * the arrow keys, Home and End. Its rows then need only one tab stop.
 */
export const listKeys = (selector: string) => (e: KeyboardEvent<HTMLElement>) => {
  if (!["ArrowDown", "ArrowUp", "Home", "End"].includes(e.key)) return;
  const all = [...e.currentTarget.querySelectorAll<HTMLElement>(selector)];
  const i = all.indexOf(document.activeElement as HTMLElement);
  if (i < 0) return;
  e.preventDefault();
  const next = { ArrowDown: i + 1, ArrowUp: i - 1, Home: 0, End: all.length - 1 }[e.key]!;
  all[next]?.focus();
};
