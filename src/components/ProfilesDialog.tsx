import { confirm, open } from "@tauri-apps/plugin-dialog";
import { FormEvent, useState } from "react";
import { commands } from "../bindings";
import type { Profile, Run, SigningFormat } from "../lib/types";
import { useAsync } from "../lib/useAsync";

interface Props {
  sessionId: number;
  repoName: string;
  profiles: Profile[];
  run: Run;
  /** Profiles changed; reload them. */
  onChanged: () => void;
  onClose: () => void;
}

const blank = (): Profile => ({
  id: crypto.randomUUID(),
  label: "",
  identity: { name: "", email: "", signing: null },
  accounts: [],
});

/** Lists, edits and deletes identity profiles. */
export function ProfilesDialog({ sessionId, repoName, profiles, run, onChanged, onClose }: Props) {
  const [editing, setEditing] = useState<Profile | null>(() =>
    profiles.length === 0 ? blank() : null,
  );

  const remove = async (p: Profile) => {
    const ok = await confirm(
      `Delete the profile “${p.label}”? Repositories using it go back to Git's own settings.`,
      { title: "Delete profile", kind: "warning", okLabel: "Delete" },
    );
    if (!ok) return;
    await run("Deleting profile", () => commands.deleteProfile(p.id));
    onChanged();
  };

  return (
    <div className="modal-backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      {editing ? (
        <ProfileForm
          key={editing.id}
          initial={editing}
          isNew={!profiles.some((p) => p.id === editing.id)}
          repoName={repoName}
          onCancel={() => (profiles.length === 0 ? onClose() : setEditing(null))}
          onSave={async (profile, use) => {
            const ok = await run("Saving profile", async () => {
              await commands.saveProfile(profile);
              if (use) await commands.setRepoProfile(sessionId, profile.id);
              return true;
            });
            onChanged();
            if (ok) onClose();
          }}
        />
      ) : (
        <div
          className="modal"
          role="dialog"
          aria-label="Profiles"
          onKeyDown={(e) => e.key === "Escape" && onClose()}
        >
          <h3>Profiles</h3>
          {profiles.length === 0 && <p className="muted">No profiles yet.</p>}
          <ul className="profile-list">
            {profiles.map((p) => (
              <li key={p.id}>
                <span className="profile-text">
                  <strong>{p.label}</strong>
                  <span className="muted">
                    {p.identity.name} &lt;{p.identity.email}&gt;
                    {p.identity.signing && " · signs commits"}
                  </span>
                </span>
                <button onClick={() => setEditing(p)}>Edit</button>
                <button onClick={() => void remove(p)}>Delete</button>
              </li>
            ))}
          </ul>
          <div className="modal-actions">
            <button onClick={() => setEditing(blank())}>New profile</button>
            <button className="primary" autoFocus onClick={onClose}>
              Done
            </button>
          </div>
        </div>
      )}
    </div>
  );
}

interface FormProps {
  initial: Profile;
  isNew: boolean;
  repoName: string;
  onSave: (profile: Profile, use: boolean) => Promise<void>;
  onCancel: () => void;
}

function ProfileForm({ initial, isNew, repoName, onSave, onCancel }: FormProps) {
  const [label, setLabel] = useState(initial.label);
  const [name, setName] = useState(initial.identity.name);
  const [email, setEmail] = useState(initial.identity.email);
  const [format, setFormat] = useState<SigningFormat | "">(initial.identity.signing?.format ?? "");
  const [key, setKey] = useState(initial.identity.signing?.key ?? "");
  const [use, setUse] = useState(isNew);
  const [linked, setLinked] = useState(initial.accounts);
  const accounts = useAsync("accounts", () => commands.accounts());

  const title = isNew ? "New profile" : "Edit profile";
  const valid = [label, name, email, format ? key : "-"].every((v) => v.trim() !== "");
  const submit = (e: FormEvent) => {
    e.preventDefault();
    void onSave(
      {
        id: initial.id,
        label: label.trim(),
        identity: {
          name: name.trim(),
          email: email.trim(),
          signing: format ? { key: key.trim(), format } : null,
        },
        accounts: linked,
      },
      use,
    );
  };
  const browse = async () => {
    const path = await open({ title: "SSH key to sign with" });
    if (path) setKey(path);
  };

  return (
    <form
      className="modal"
      role="dialog"
      aria-label={title}
      onSubmit={submit}
      onKeyDown={(e) => e.key === "Escape" && onCancel()}
    >
      <h3>{title}</h3>
      <label className="field">
        Profile name
        <input
          autoFocus
          value={label}
          onChange={(e) => setLabel(e.currentTarget.value)}
          placeholder="Work"
        />
      </label>
      <label className="field">
        Author name
        <input value={name} onChange={(e) => setName(e.currentTarget.value)} spellCheck={false} />
      </label>
      <label className="field">
        Author email
        <input value={email} onChange={(e) => setEmail(e.currentTarget.value)} spellCheck={false} />
      </label>
      <label className="field">
        Commit signing
        <select
          value={format}
          onChange={(e) => setFormat(e.currentTarget.value as SigningFormat | "")}
        >
          <option value="">Use Git&apos;s own settings</option>
          <option value="gpg">Sign with a GPG key</option>
          <option value="ssh">Sign with an SSH key</option>
        </select>
      </label>
      {format && (
        <div className="field-row">
          <label className="field">
            {format === "gpg" ? "GPG key ID" : "SSH key file"}
            <input value={key} onChange={(e) => setKey(e.currentTarget.value)} spellCheck={false} />
          </label>
          {format === "ssh" && (
            <button type="button" onClick={() => void browse()}>
              Browse…
            </button>
          )}
        </div>
      )}
      {accounts.data && accounts.data.length > 0 && (
        <div className="field">
          Hosting accounts to prefer
          {accounts.data.map((a) => (
            <label key={a.id} className="toggle">
              <input
                type="checkbox"
                checked={linked.includes(a.id)}
                onChange={(e) =>
                  setLinked(
                    e.currentTarget.checked ? [...linked, a.id] : linked.filter((l) => l !== a.id),
                  )
                }
              />
              {a.id}
            </label>
          ))}
        </div>
      )}
      {isNew && (
        <label className="toggle">
          <input type="checkbox" checked={use} onChange={(e) => setUse(e.currentTarget.checked)} />
          Use in {repoName}
        </label>
      )}
      <div className="modal-actions">
        <button type="button" onClick={onCancel}>
          Cancel
        </button>
        <button type="submit" className="primary" disabled={!valid}>
          Save
        </button>
      </div>
    </form>
  );
}
