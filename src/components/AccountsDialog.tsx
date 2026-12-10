import { Channel } from "@tauri-apps/api/core";
import { confirm } from "@tauri-apps/plugin-dialog";
import { FormEvent, useEffect, useRef, useState } from "react";
import { commands, type IpcError_Serialize } from "../bindings";
import { errorMessage } from "../lib/format";
import { nextOpId } from "../lib/network";
import type { Account, DeviceCode, Provider } from "../lib/types";
import { useAsync } from "../lib/useAsync";

const PROVIDERS: Record<Provider, { name: string; server: string }> = {
  gitHub: { name: "GitHub", server: "github.com" },
  gitLab: { name: "GitLab", server: "gitlab.com" },
};

const hostOf = (account: Account) => account.url.replace(/^https?:[/][/]/, "");

/** Where the user can create a token with the access Trellis needs. */
function tokenPage(provider: Provider, server: string) {
  const base = /^https?:[/][/]/.test(server) ? server : `https://${server}`;
  return provider === "gitHub"
    ? `${base}/settings/tokens/new?description=Trellis&scopes=repo`
    : `${base}/-/user_settings/personal_access_tokens?name=Trellis&scopes=api`;
}

/** Lists hosting accounts and signs in to new ones. */
export function AccountsDialog({
  onChanged,
  onClose,
}: {
  onChanged: () => void;
  onClose: () => void;
}) {
  const [tick, setTick] = useState(0);
  const accounts = useAsync(`${tick}`, () => commands.accounts(), "accounts");
  const browser = useAsync("browser", () => commands.browserSignInProviders());
  const [provider, setProvider] = useState<Provider>("gitHub");
  const [server, setServer] = useState(PROVIDERS.gitHub.server);
  const [token, setToken] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [code, setCode] = useState<DeviceCode | null>(null);
  const opId = useRef<number | null>(null);

  const cancel = () => {
    if (opId.current !== null) void commands.cancelOp(opId.current);
  };
  // Closing the dialog gives up on a sign-in that is waiting for the browser.
  useEffect(() => cancel, []);

  const attempt = async (fn: () => Promise<unknown>) => {
    setBusy(true);
    setError(null);
    try {
      await fn();
      setToken("");
      setTick((t) => t + 1);
      onChanged();
    } catch (err) {
      if ((err as Partial<IpcError_Serialize> | undefined)?.kind !== "cancelled")
        setError(errorMessage(err));
    } finally {
      setBusy(false);
      setCode(null);
      opId.current = null;
    }
  };

  const withToken = (e: FormEvent) => {
    e.preventDefault();
    void attempt(() => commands.signInWithToken(provider, server, token));
  };
  const withBrowser = () =>
    attempt(() => {
      opId.current = nextOpId();
      const channel = new Channel<DeviceCode>();
      channel.onmessage = setCode;
      return commands.signInWithBrowser(opId.current, provider, channel);
    });
  const open = (url: string) =>
    commands.openWebPage(url).catch((err: unknown) => setError(errorMessage(err)));
  const remove = async (account: Account) => {
    const ok = await confirm(
      `Sign out ${account.id}? Trellis deletes its token from this computer. To revoke it, use the settings on ${hostOf(account)}.`,
      { title: "Sign out", okLabel: "Sign out" },
    );
    if (ok) await attempt(() => commands.removeAccount(account.id));
  };

  const canUseBrowser =
    browser.data?.includes(provider) && server.trim() === PROVIDERS[provider].server;

  return (
    <div className="modal-backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div
        className="modal"
        role="dialog"
        aria-label="Hosting accounts"
        onKeyDown={(e) => e.key === "Escape" && onClose()}
      >
        <h3>Hosting accounts</h3>
        <p className="muted">
          Used for pull requests and CI status. Fetching and pushing keep using Git&apos;s own
          credentials.
        </p>
        <ul className="profile-list">
          {accounts.data?.map((a) => (
            <li key={a.id}>
              <span className="profile-text">
                <strong>{a.login}</strong>
                <span className="muted">
                  {PROVIDERS[a.provider].name} · {hostOf(a)}
                </span>
              </span>
              <button disabled={busy} onClick={() => void remove(a)}>
                Sign out
              </button>
            </li>
          ))}
        </ul>
        {code ? (
          <div className="device-code">
            <p>Enter this code in your browser, then approve Trellis:</p>
            <code>{code.userCode}</code>
            <div className="modal-actions">
              <button onClick={cancel}>Cancel sign-in</button>
              <button
                className="primary"
                onClick={() => {
                  void navigator.clipboard?.writeText(code.userCode);
                  void open(code.url);
                }}
              >
                Copy code and open browser
              </button>
            </div>
          </div>
        ) : (
          <form onSubmit={withToken}>
            <div className="field-row">
              <label className="field">
                Provider
                <select
                  value={provider}
                  onChange={(e) => {
                    const next = e.currentTarget.value as Provider;
                    // Keep a self-managed server's address.
                    if (server === PROVIDERS[provider].server) setServer(PROVIDERS[next].server);
                    setProvider(next);
                  }}
                >
                  {Object.entries(PROVIDERS).map(([id, p]) => (
                    <option key={id} value={id}>
                      {p.name}
                    </option>
                  ))}
                </select>
              </label>
              <label className="field">
                Server
                <input
                  value={server}
                  onChange={(e) => setServer(e.currentTarget.value)}
                  spellCheck={false}
                />
              </label>
            </div>
            {canUseBrowser && (
              <button
                type="button"
                className="primary"
                disabled={busy}
                onClick={() => void withBrowser()}
              >
                Sign in with browser
              </button>
            )}
            <label className="field">
              {canUseBrowser ? "Or use a personal access token" : "Personal access token"}
              <input
                type="password"
                value={token}
                onChange={(e) => setToken(e.currentTarget.value)}
                autoComplete="off"
                spellCheck={false}
              />
            </label>
            <p className="muted small">
              Needs the “{provider === "gitHub" ? "repo" : "api"}” scope.{" "}
              <button
                type="button"
                className="link"
                disabled={!server.trim()}
                onClick={() => void open(tokenPage(provider, server.trim()))}
              >
                Create one in the browser
              </button>
            </p>
            {error && <p className="error">{error}</p>}
            <div className="modal-actions">
              <button type="button" onClick={onClose}>
                Close
              </button>
              <button type="submit" disabled={busy || !token.trim() || !server.trim()}>
                {busy ? "Signing in…" : "Sign in with token"}
              </button>
            </div>
          </form>
        )}
      </div>
    </div>
  );
}
