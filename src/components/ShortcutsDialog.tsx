import { KeyboardEvent, useState } from "react";
import {
  bind,
  COMMAND_IDS,
  COMMANDS,
  isBindable,
  keyOf,
  resetAllShortcuts,
  resetShortcut,
  useShortcuts,
  type CommandId,
} from "../lib/shortcuts";

/** Lists every command's shortcut and lets the user change it. */
export function ShortcutsDialog({ onClose }: { onClose: () => void }) {
  const [filter, setFilter] = useState("");
  const [recording, setRecording] = useState<CommandId | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const shortcuts = useShortcuts();

  const reportLosers = (losers: CommandId[]) =>
    setNotice(
      losers.length > 0
        ? `No longer the shortcut for: ${losers.map((l) => COMMANDS[l].label).join(", ")}`
        : null,
    );

  const record = (id: CommandId) => (e: KeyboardEvent) => {
    if (recording !== id) return;
    e.preventDefault();
    e.stopPropagation();
    if (e.key === "Escape") {
      setRecording(null);
      return;
    }
    const key = keyOf(e.nativeEvent);
    if (key === null) return;
    if (!isBindable(key)) {
      setNotice(`${key} is reserved. Pick another key with Ctrl or Alt, or a function key.`);
      return;
    }
    reportLosers(bind(id, key));
    setRecording(null);
  };

  const words = filter.toLowerCase().split(/\s+/);
  const ids = COMMAND_IDS.filter((id) => {
    const { group, label } = COMMANDS[id];
    const text = `${group} ${label} ${shortcuts.text(id)}`.toLowerCase();
    return words.every((w) => text.includes(w));
  });

  return (
    <div className="modal-backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div
        className="modal shortcuts"
        role="dialog"
        aria-label="Keyboard shortcuts"
        onKeyDown={(e) => {
          if (e.key !== "Escape") return;
          e.stopPropagation();
          onClose();
        }}
      >
        <h3>Keyboard shortcuts</h3>
        <input
          autoFocus
          value={filter}
          onChange={(e) => setFilter(e.currentTarget.value)}
          placeholder="Filter by name or key"
          aria-label="Filter shortcuts"
          spellCheck={false}
        />
        <ul>
          {ids.map((id) => {
            const { group, label } = COMMANDS[id];
            return (
              <li key={id}>
                <span className="palette-label">{label}</span>
                <span className="palette-group muted">{group}</span>
                {shortcuts.isCustom(id) && (
                  <button className="link" onClick={() => reportLosers(resetShortcut(id))}>
                    Reset
                  </button>
                )}
                {shortcuts.text(id) && (
                  <button
                    className="link"
                    aria-label={`Remove the shortcut for ${label}`}
                    onClick={() => reportLosers(bind(id, null))}
                  >
                    Remove
                  </button>
                )}
                <button
                  className="shortcut-key"
                  aria-label={`Change the shortcut for ${label}`}
                  onClick={() => {
                    setNotice(null);
                    setRecording(id);
                  }}
                  onKeyDown={record(id)}
                  onBlur={() => setRecording((r) => (r === id ? null : r))}
                >
                  {recording === id ? "Press keys…" : shortcuts.text(id) || "None"}
                </button>
              </li>
            );
          })}
        </ul>
        {ids.length === 0 && <p className="muted">No matching commands.</p>}
        <p className="muted small" role="status">
          {notice ?? "Click a shortcut, then press the new keys. Esc cancels."}
        </p>
        <div className="modal-actions">
          <button
            disabled={!shortcuts.anyCustom}
            onClick={() => {
              resetAllShortcuts();
              setNotice(null);
            }}
          >
            Reset all
          </button>
          <button className="primary" onClick={onClose}>
            Done
          </button>
        </div>
      </div>
    </div>
  );
}
