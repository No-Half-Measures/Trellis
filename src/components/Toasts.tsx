import { useCallback, useState } from "react";

export interface Toast {
  id: number;
  kind: "info" | "error";
  text: string;
  /** Extra output, such as git's stderr or hook output. */
  detail?: string | null;
  /** A button on the toast, such as Undo. */
  action?: { label: string; onClick: () => void };
}

const INFO_MS = 4000;
/** Long enough to reach a toast's button, such as Undo. */
const ACTION_MS = 10000;
let nextId = 1;

export function useToasts() {
  const [toasts, setToasts] = useState<Toast[]>([]);
  const dismiss = useCallback((id: number) => setToasts((t) => t.filter((x) => x.id !== id)), []);
  const push = useCallback(
    (toast: Omit<Toast, "id">) => {
      const id = nextId++;
      setToasts((t) => [...t.slice(-4), { ...toast, id }]);
      // Errors stay until dismissed so their output can be read.
      if (toast.kind === "info") setTimeout(() => dismiss(id), toast.action ? ACTION_MS : INFO_MS);
    },
    [dismiss],
  );
  return { toasts, push, dismiss };
}

export function Toasts({
  toasts,
  onDismiss,
}: {
  toasts: Toast[];
  onDismiss: (id: number) => void;
}) {
  // Screen readers only announce what is added to an existing region.
  return (
    <div className="toasts" role="log" aria-label="Notifications">
      {toasts.map((t) => (
        <div
          key={t.id}
          className={`toast ${t.kind}`}
          role={t.kind === "error" ? "alert" : undefined}
        >
          <div className="toast-head">
            <span>{t.text}</span>
            {t.action && (
              <button
                className="link"
                onClick={() => {
                  onDismiss(t.id);
                  t.action?.onClick();
                }}
              >
                {t.action.label}
              </button>
            )}
            <button className="link" onClick={() => onDismiss(t.id)} aria-label="Dismiss">
              ✕
            </button>
          </div>
          {t.detail && <pre className="toast-detail">{t.detail}</pre>}
        </div>
      ))}
    </div>
  );
}
