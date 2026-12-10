import { Channel } from "@tauri-apps/api/core";
import { useState } from "react";
import { commands } from "../bindings";
import { errorMessage } from "../lib/format";
import type { AvailableUpdate } from "../lib/types";
import { Modal } from "./Modal";

/** Shows what is new and installs it. */
export function UpdateDialog({
  update,
  onClose,
}: {
  update: AvailableUpdate;
  onClose: () => void;
}) {
  /** Percent downloaded; `null` when not installing. */
  const [progress, setProgress] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);
  const installing = progress !== null;

  const install = async () => {
    setProgress(0);
    setError(null);
    const channel = new Channel<number>();
    channel.onmessage = setProgress;
    try {
      // Ends the app when it succeeds.
      await commands.installUpdate(channel);
    } catch (err) {
      setError(errorMessage(err));
      setProgress(null);
    }
  };

  return (
    <Modal label="Update Trellis" onClose={() => !installing && onClose()}>
      <h3>Trellis {update.version} is available</h3>
      {update.notes && <pre className="update-notes">{update.notes}</pre>}
      <p className="muted">
        Trellis closes to install it and opens again. Commit messages you have not used yet are lost
        and open terminals end.
      </p>
      {installing && <progress aria-label="Download" max={100} value={progress} />}
      {error && <p className="error">{error}</p>}
      <div className="modal-actions">
        <button disabled={installing} onClick={onClose}>
          Later
        </button>
        <button className="primary" autoFocus disabled={installing} onClick={() => void install()}>
          {installing ? "Installing…" : "Install and restart"}
        </button>
      </div>
    </Modal>
  );
}
