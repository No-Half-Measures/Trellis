import type { CommitState, CommitStatus } from "../lib/types";

const ICONS: Record<CommitState, string> = { success: "✓", failure: "✕", pending: "●" };
export const STATE_TEXT: Record<CommitState, string> = {
  success: "CI passed",
  failure: "CI failed",
  pending: "CI is running",
};

interface Props {
  status: CommitStatus | undefined;
  onOpen: (url: string) => void;
}

/** A commit's CI result; a click opens its details in the browser. */
export function StatusBadge({ status, onOpen }: Props) {
  if (!status) return null;
  const text = STATE_TEXT[status.state];
  return (
    <button
      className={`ci-badge ${status.state}`}
      title={`${text}. Click for details.`}
      aria-label={text}
      tabIndex={-1}
      onClick={(e) => {
        e.stopPropagation();
        onOpen(status.url);
      }}
      onDoubleClick={(e) => e.stopPropagation()}
    >
      {ICONS[status.state]}
    </button>
  );
}
