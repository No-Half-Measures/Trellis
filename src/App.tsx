import { useEffect, useEffectEvent, useRef, useState } from "react";
import { commands } from "./bindings";
import { AccountsDialog } from "./components/AccountsDialog";
import { AskpassDialog } from "./components/AskpassDialog";
import { CommandPalette } from "./components/CommandPalette";
import { EditorDialog } from "./components/EditorDialog";
import { RepoView, type RepoHandle } from "./components/RepoView";
import { ShortcutsDialog } from "./components/ShortcutsDialog";
import { SettingsDialog } from "./components/SettingsDialog";
import { UpdateDialog } from "./components/UpdateDialog";
import { ToolbarIcon } from "./components/ToolbarIcon";
import { pickFolder, Welcome } from "./components/Welcome";
import type { OpenedRepo, Preferences } from "./lib/types";
import { COMMAND_IDS, COMMANDS } from "./lib/commands";
import { errorMessage, samePath } from "./lib/format";
import {
  commandFor,
  editsText,
  isReload,
  keyOf,
  TERMINAL_COMMANDS,
  useShortcuts,
  type CommandMap,
  type PaletteItem,
} from "./lib/shortcuts";
import { useAsync } from "./lib/useAsync";
import { useUpdate } from "./lib/useUpdate";
import "./App.css";

const TAB_MIME = "application/x-trellis-tab";

function reuseTab(tabs: OpenedRepo[], repo: OpenedRepo) {
  const existing = tabs.find((t) => samePath(t.path, repo.path));
  if (existing) commands.closeRepo(repo.sessionId);
  return existing;
}

export default function App() {
  const [tabs, setTabs] = useState<OpenedRepo[]>([]);
  const [dragging, setDragging] = useState<number | null>(null);
  // `null` shows the welcome page.
  const [active, setActive] = useState<number | null>(null);
  const git = useAsync("git", () => commands.gitInfo());
  const [openError, setOpenError] = useState<string | null>(null);
  const startupStarted = useRef(false);
  const restored = useRef(false);
  const [palette, setPalette] = useState<PaletteItem[] | null>(null);
  const [shortcutsOpen, setShortcutsOpen] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  /** `null` until loaded. */
  const [preferences, setPreferences] = useState<Preferences | null>(null);
  const info = useAsync("info", () => commands.appInfo());
  const { update, check: checkUpdate } = useUpdate(
    Boolean(info.data?.updates && preferences?.checkUpdates),
  );
  const [updateOpen, setUpdateOpen] = useState(false);
  const [accountsOpen, setAccountsOpen] = useState(false);
  /** Bumped when hosting accounts change. */
  const [accountsTick, setAccountsTick] = useState(0);
  const repoView = useRef<RepoHandle>(null);
  const shortcuts = useShortcuts();

  const onOpened = (repo: OpenedRepo) => {
    setOpenError(null);
    const existing = reuseTab(tabs, repo);
    if (!existing) setTabs((t) => [...t, repo]);
    setActive((existing ?? repo).sessionId);
  };

  const finishStartup = useEffectEvent((repos: OpenedRepo[], selected: string | null) => {
    const opened = [...tabs];
    for (const repo of repos) {
      if (!reuseTab(opened, repo)) opened.push(repo);
    }
    restored.current = true;
    setTabs(opened);
    if (selected !== null) {
      const match = opened.find((t) => samePath(t.path, selected));
      setActive((match ?? opened[opened.length - 1])?.sessionId ?? null);
    }
  });

  useEffect(() => {
    // Guard against StrictMode's double effect run opening tabs twice.
    if (startupStarted.current) return;
    startupStarted.current = true;
    void commands.preferences().then(setPreferences);
    Promise.all([commands.openTabs(), commands.startupPaths()]).then(async ([saved, paths]) => {
      const results = await Promise.allSettled(saved.paths.map((path) => commands.openRepo(path)));
      const opened: OpenedRepo[] = [];
      for (const result of results) {
        if (result.status === "fulfilled") opened.push(result.value);
      }
      let selected = saved.active;
      for (const path of paths) {
        try {
          const repo = await commands.openRepo(path);
          opened.push(repo);
          selected = repo.path;
        } catch (err) {
          setOpenError(errorMessage(err));
        }
      }
      finishStartup(opened, selected);
    });
  }, []);

  useEffect(() => {
    if (!restored.current) return;
    commands
      .saveOpenTabs({
        paths: tabs.map((t) => t.path),
        active: tabs.find((t) => t.sessionId === active)?.path ?? null,
      })
      .catch(() => {});
  }, [tabs, active]);

  const closeTab = (id: number) => {
    commands.closeRepo(id);
    const remaining = tabs.filter((t) => t.sessionId !== id);
    setTabs(remaining);
    if (active === id) setActive(remaining[remaining.length - 1]?.sessionId ?? null);
  };

  const activeIndex = tabs.findIndex((t) => t.sessionId === active);
  const current = tabs[activeIndex];

  const moveTab = (from: number, to: number) => {
    const reordered = [...tabs];
    const [tab] = reordered.splice(from, 1);
    reordered.splice(to, 0, tab);
    setTabs(reordered);
  };

  const openPath = async (path: string) => {
    try {
      onOpened(await commands.openRepo(path));
    } catch (err) {
      setOpenError(errorMessage(err));
      setActive(null);
    }
  };

  const switchTab = (step: number) => {
    const i = activeIndex;
    const next = i < 0 ? (step > 0 ? 0 : tabs.length - 1) : (i + step + tabs.length) % tabs.length;
    setActive(tabs[next].sessionId);
  };

  const allCommands = (): CommandMap => ({
    "app.palette": { run: () => void openPalette() },
    "app.shortcuts": { run: () => setShortcutsOpen(true) },
    "app.settings": { disabled: !preferences, run: () => setSettingsOpen(true) },
    "app.accounts": { run: () => setAccountsOpen(true) },
    "app.open": {
      run: async () => {
        const dir = await pickFolder("Open repository");
        if (dir) await openPath(dir);
      },
    },
    "app.newTab": { run: () => setActive(null) },
    "app.closeTab": { disabled: !current, run: () => current && closeTab(current.sessionId) },
    "app.nextTab": { disabled: tabs.length === 0, run: () => switchTab(1) },
    "app.previousTab": { disabled: tabs.length === 0, run: () => switchTab(-1) },
    "app.moveTabLeft": {
      disabled: activeIndex <= 0,
      run: () => moveTab(activeIndex, activeIndex - 1),
    },
    "app.moveTabRight": {
      disabled: !current || activeIndex === tabs.length - 1,
      run: () => moveTab(activeIndex, activeIndex + 1),
    },
    ...repoView.current?.commands(),
  });

  const openPalette = async () => {
    const recent = await commands.recentRepos().catch(() => []);
    const available = allCommands();
    setPalette([
      ...COMMAND_IDS.flatMap((id) => {
        const command = available[id];
        if (!command || command.disabled || id === "app.palette") return [];
        const { group, label } = COMMANDS[id];
        return [{ group, label, keys: shortcuts.text(id), run: command.run }];
      }),
      ...tabs
        .filter((t) => t.sessionId !== active)
        .map((t) => ({
          group: "Tab",
          label: `Switch to ${t.name}`,
          run: () => setActive(t.sessionId),
        })),
      ...recent
        .filter((r) => !tabs.some((t) => samePath(t.path, r.path)))
        .map((r) => ({ group: r.path, label: `Open ${r.name}`, run: () => void openPath(r.path) })),
      ...(repoView.current?.more() ?? []),
    ]);
  };

  // Re-added on every render so it sees the current tabs.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const key = keyOf(e);
      if (key === null || e.defaultPrevented) return;
      if (isReload(key)) e.preventDefault();
      const id = commandFor(key);
      if (!id || editsText(e, key) || document.querySelector(".modal-backdrop, .context-menu"))
        return;
      const inTerminal = e.target instanceof Element && e.target.closest(".terminal-screen");
      if (inTerminal && !TERMINAL_COMMANDS.includes(id)) return;
      e.preventDefault();
      const command = allCommands()[id];
      if (command && !command.disabled && !e.repeat) command.run();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  // The web view's own menu can reload the page. It is only useful for text.
  useEffect(() => {
    const onMenu = (e: MouseEvent) => {
      const text = e.target instanceof Element && e.target.closest("input, textarea");
      if (!text && !window.getSelection()?.toString()) e.preventDefault();
    };
    window.addEventListener("contextmenu", onMenu);
    return () => window.removeEventListener("contextmenu", onMenu);
  }, []);

  return (
    <div className="app">
      <nav className="tabs" aria-label="Open repositories">
        {tabs.map((t, index) => (
          <div
            key={t.sessionId}
            className={`tab${t.sessionId === active ? " active" : ""}${t.sessionId === dragging ? " dragging" : ""}`}
            title={t.path}
            draggable
            onDragStart={(e) => {
              setDragging(t.sessionId);
              e.dataTransfer.setData(TAB_MIME, String(t.sessionId));
              e.dataTransfer.effectAllowed = "move";
            }}
            onDragOver={(e) => {
              if (!e.dataTransfer.types.includes(TAB_MIME)) return;
              e.preventDefault();
              e.dataTransfer.dropEffect = "move";
              const from = tabs.findIndex((tab) => tab.sessionId === dragging);
              if (from < 0 || from === index) return;
              const rect = e.currentTarget.getBoundingClientRect();
              const midpoint = rect.left + rect.width / 2;
              if (from < index ? e.clientX > midpoint : e.clientX < midpoint) moveTab(from, index);
            }}
            onDrop={(e) => {
              if (!e.dataTransfer.types.includes(TAB_MIME)) return;
              e.preventDefault();
              setDragging(null);
            }}
            onDragEnd={() => setDragging(null)}
            onClick={() => setActive(t.sessionId)}
            onAuxClick={(e) => e.button === 1 && closeTab(t.sessionId)}
          >
            <button
              className="row-button"
              aria-current={t.sessionId === active ? "page" : undefined}
            >
              {t.name}
            </button>
            <button
              className="tab-close"
              aria-label={`Close ${t.name}`}
              onClick={(e) => {
                e.stopPropagation();
                closeTab(t.sessionId);
              }}
            >
              ✕
            </button>
          </div>
        ))}
        <button
          className={`tab new${active === null ? " active" : ""}`}
          onClick={() => setActive(null)}
          title="Open, clone or create a repository"
          aria-label="New tab"
          aria-current={active === null ? "page" : undefined}
        >
          +
        </button>
      </nav>

      <div className="content">
        {tabs.map((t) => (
          <RepoView
            key={t.sessionId}
            ref={t.sessionId === active ? repoView : null}
            repo={t}
            active={t.sessionId === active}
            onOpen={(path) => void openPath(path)}
            accountsTick={accountsTick}
            autoFetchMinutes={preferences?.autoFetchMinutes ?? 0}
            onAccounts={() => setAccountsOpen(true)}
            onSettings={() => setSettingsOpen(true)}
          />
        ))}
        {!current && (
          <>
            {openError && <p className="error">{openError}</p>}
            <Welcome onOpened={onOpened} gitError={git.error} />
          </>
        )}
      </div>

      <footer className="statusbar">
        <span>{current ? current.path : ""}</span>
        <span className="statusbar-right">
          {update && (
            <button className="link" onClick={() => setUpdateOpen(true)}>
              Update to {update.version}
            </button>
          )}
          <button
            className="status-action"
            aria-label="Show command palette"
            title={shortcuts.hint("Show command palette", "app.palette")}
            onClick={() => void openPalette()}
          >
            <ToolbarIcon name="commands" />
          </button>
          <button
            className="status-action"
            aria-label="Settings"
            title={shortcuts.hint("Settings", "app.settings")}
            disabled={!preferences}
            onClick={() => setSettingsOpen(true)}
          >
            <ToolbarIcon name="settings" />
          </button>
          {git.error ? (
            <span className="error-text">{git.error}</span>
          ) : git.data ? (
            `git ${git.data.version}`
          ) : (
            "Locating git…"
          )}
        </span>
      </footer>
      {palette && <CommandPalette items={palette} onClose={() => setPalette(null)} />}
      {settingsOpen && preferences && (
        <SettingsDialog
          preferences={preferences}
          onChange={setPreferences}
          info={info.data}
          onCheckUpdate={checkUpdate}
          onUpdate={() => {
            setSettingsOpen(false);
            setUpdateOpen(true);
          }}
          onShortcuts={() => {
            setSettingsOpen(false);
            setShortcutsOpen(true);
          }}
          onAccounts={() => {
            setSettingsOpen(false);
            setAccountsOpen(true);
          }}
          onClose={() => setSettingsOpen(false)}
        />
      )}
      {updateOpen && update && (
        <UpdateDialog update={update} onClose={() => setUpdateOpen(false)} />
      )}
      {shortcutsOpen && <ShortcutsDialog onClose={() => setShortcutsOpen(false)} />}
      {accountsOpen && (
        <AccountsDialog
          onChanged={() => setAccountsTick((t) => t + 1)}
          onClose={() => setAccountsOpen(false)}
        />
      )}
      <EditorDialog />
      <AskpassDialog />
    </div>
  );
}
