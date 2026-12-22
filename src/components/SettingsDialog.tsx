import { open } from "@tauri-apps/plugin-dialog";
import { useState } from "react";
import { commands } from "../bindings";
import { errorMessage } from "../lib/format";
import type { AppInfo, AvailableUpdate, Preferences } from "../lib/types";
import { useAsync } from "../lib/useAsync";
import { Modal } from "./Modal";

const THEMES: Record<Preferences["theme"], string> = {
  system: "Same as Windows",
  light: "Light",
  dark: "Midnight (dark)",
};
const ZOOMS = [80, 90, 100, 110, 125, 150];
const FETCH_MINUTES = [1, 5, 10, 30, 60];

interface Props {
  preferences: Preferences;
  onChange: (preferences: Preferences) => void;
  info: AppInfo | undefined;
  onCheckUpdate: () => Promise<AvailableUpdate | null>;
  /** Shows the update that was found. */
  onUpdate: () => void;
  onShortcuts: () => void;
  onAccounts: () => void;
  onClose: () => void;
}

/** App-wide settings. Changes apply and are saved at once. */
export function SettingsDialog({
  preferences,
  onChange,
  info,
  onCheckUpdate,
  onUpdate,
  onShortcuts,
  onAccounts,
  onClose,
}: Props) {
  const [error, setError] = useState<string | null>(null);
  const detected = useAsync(preferences.editor ? null : "editor", commands.detectedEditor);
  const [checked, setChecked] = useState<"checking" | "latest" | null>(null);

  const checkUpdate = async () => {
    setChecked("checking");
    setError(null);
    try {
      if (await onCheckUpdate()) onUpdate();
      else setChecked("latest");
    } catch (err) {
      setError(`Could not check for updates: ${errorMessage(err)}`);
      setChecked(null);
    }
  };

  const change = (part: Partial<Preferences>) => {
    const next = { ...preferences, ...part };
    onChange(next);
    commands.savePreferences(next).then(
      () => setError(null),
      (err) => setError(`Could not save the settings: ${errorMessage(err)}`),
    );
  };

  const chooseEditor = async () => {
    try {
      const editor = await open({
        title: "Choose editor",
        filters: [{ name: "Programs", extensions: ["exe"] }],
      });
      if (editor) change({ editor });
    } catch (err) {
      setError(errorMessage(err));
    }
  };

  return (
    <Modal label="Settings" onClose={onClose}>
      <h3>Settings</h3>
      <div className="field-row">
        <label className="field">
          Theme
          <select
            autoFocus
            value={preferences.theme}
            onChange={(e) => change({ theme: e.currentTarget.value as Preferences["theme"] })}
          >
            {Object.entries(THEMES).map(([id, name]) => (
              <option key={id} value={id}>
                {name}
              </option>
            ))}
          </select>
        </label>
        <label className="field">
          Size
          <NumberSelect
            value={preferences.zoom}
            options={ZOOMS}
            text={(n) => `${n}%`}
            onChange={(zoom) => change({ zoom })}
          />
        </label>
      </div>
      <label className="field">
        Fetch from remotes in the background
        <NumberSelect
          value={preferences.autoFetchMinutes}
          options={[0, ...FETCH_MINUTES]}
          text={(n) => (n === 0 ? "Never" : n === 1 ? "Every minute" : `Every ${n} minutes`)}
          onChange={(autoFetchMinutes) => change({ autoFetchMinutes })}
        />
      </label>
      <div className="field-row" role="group" aria-label="Editor">
        <div className="field">
          Editor
          <span className="muted" role="status" style={{ overflowWrap: "anywhere" }}>
            {preferences.editor ??
              (detected.data ? "Visual Studio Code (found automatically)" : "None chosen")}
          </span>
        </div>
        <button onClick={() => void chooseEditor()}>Choose…</button>
        {preferences.editor && (
          <button className="link" onClick={() => change({ editor: null })}>
            Use automatic
          </button>
        )}
      </div>
      <p>
        <button className="link" onClick={onShortcuts}>
          Keyboard shortcuts…
        </button>{" "}
        <button className="link" onClick={onAccounts}>
          Hosting accounts…
        </button>
      </p>
      {info?.updates && (
        <label className="toggle">
          <input
            type="checkbox"
            checked={preferences.checkUpdates}
            onChange={(e) => change({ checkUpdates: e.currentTarget.checked })}
          />
          Look for new versions once a day
        </label>
      )}
      {info && (
        <p className="muted" role="status">
          Trellis {info.version}.{" "}
          {info.updates &&
            (checked === "latest" ? (
              "This is the newest version."
            ) : (
              <button
                className="link"
                disabled={checked === "checking"}
                onClick={() => void checkUpdate()}
              >
                {checked === "checking" ? "Checking…" : "Check for updates"}
              </button>
            ))}
        </p>
      )}
      {(error || detected.error) && <p className="error">{error || detected.error}</p>}
      <div className="modal-actions">
        <button className="primary" onClick={onClose}>
          Done
        </button>
      </div>
    </Modal>
  );
}

interface NumberSelectProps {
  value: number;
  options: number[];
  text: (n: number) => string;
  onChange: (n: number) => void;
}

/** Also lists `value` if it is not an option, as after editing the settings file. */
function NumberSelect({ value, options, text, onChange }: NumberSelectProps) {
  const all = options.includes(value) ? options : [...options, value].sort((a, b) => a - b);
  return (
    <select value={value} onChange={(e) => onChange(Number(e.currentTarget.value))}>
      {all.map((n) => (
        <option key={n} value={n}>
          {text(n)}
        </option>
      ))}
    </select>
  );
}
