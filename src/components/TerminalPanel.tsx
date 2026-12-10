import { Channel } from "@tauri-apps/api/core";
import { FitAddon } from "@xterm/addon-fit";
import { Terminal, type ITheme } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import { PointerEvent as ReactPointerEvent, useEffect, useRef, useState } from "react";
import { commands, type TerminalEvent } from "../bindings";
import { errorMessage, savePref } from "../lib/format";
import { commandFor, keyOf, TERMINAL_COMMANDS } from "../lib/shortcuts";
import { useAsync } from "../lib/useAsync";

const SHELL_KEY = "trellis.shell";
const HEIGHT_KEY = "trellis.terminalHeight";
const MIN_HEIGHT = 100;
/** Output chunks handled before telling the backend, which pauses at 64. */
const ACK_EVERY = 16;

const pref = (key: string) => {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
};

function theme(): ITheme {
  const css = getComputedStyle(document.documentElement);
  const color = (name: string) => css.getPropertyValue(name).trim();
  return {
    background: color("--panel"),
    foreground: color("--text"),
    cursor: color("--text"),
    cursorAccent: color("--panel"),
    selectionBackground: color("--select"),
  };
}

/** A Windows build number that tells xterm whether the console rewraps lines itself. */
async function windowsBuild() {
  const data = (
    navigator as {
      userAgentData?: {
        getHighEntropyValues: (hints: string[]) => Promise<{ platformVersion?: string }>;
      };
    }
  ).userAgentData;
  const version = await data?.getHighEntropyValues(["platformVersion"]).catch(() => null);
  // Windows 11 reports 13 or later.
  return parseInt(version?.platformVersion ?? "0") >= 13 ? 22000 : 19045;
}

/** Connects a new shell to `host`; returns a function that ends it. */
function startTerminal(
  host: HTMLElement,
  sessionId: number,
  shell: string,
  onExit: () => void,
): () => void {
  let disposed = false;
  const cleanup: (() => void)[] = [];

  const start = async () => {
    const buildNumber = await windowsBuild();
    if (disposed) return;
    const term = new Terminal({
      fontFamily: getComputedStyle(document.documentElement).getPropertyValue("--mono"),
      fontSize: 13,
      scrollback: 10_000,
      minimumContrastRatio: 4.5,
      theme: theme(),
      windowsPty: { backend: "conpty", buildNumber },
      // Output must not be able to open pages in the app.
      linkHandler: { activate: () => {} },
    });
    const fit = new FitAddon();
    term.loadAddon(fit);
    term.open(host);
    fit.fit();
    term.focus();
    cleanup.push(() => term.dispose());

    term.attachCustomKeyEventHandler((e) => {
      const key = e.type === "keydown" ? keyOf(e) : null;
      if (key === null) return true;
      const command = commandFor(key);
      if (command && TERMINAL_COMMANDS.includes(command)) return false;
      if (key === "Ctrl+Shift+C" || (key === "Ctrl+C" && term.hasSelection())) {
        e.preventDefault();
        void navigator.clipboard?.writeText(term.getSelection());
        term.clearSelection();
        return false;
      }
      // Left to the browser, whose paste event xterm handles.
      return key !== "Ctrl+V" && key !== "Ctrl+Shift+V";
    });

    const dark = window.matchMedia("(prefers-color-scheme: dark)");
    const onScheme = () => (term.options.theme = theme());
    dark.addEventListener("change", onScheme);
    cleanup.push(() => dark.removeEventListener("change", onScheme));

    let timer: ReturnType<typeof setTimeout> | undefined;
    const observer = new ResizeObserver(() => {
      clearTimeout(timer);
      // Hidden terminals have no size and keep their old one.
      timer = setTimeout(() => host.clientHeight > 0 && fit.fit(), 50);
    });
    observer.observe(host);
    cleanup.push(() => {
      clearTimeout(timer);
      observer.disconnect();
    });

    // Output can arrive, and need an answer, before `terminalOpen` returns the id.
    let id: number | null = null;
    let handled = 0;
    const ack = () => {
      if (id === null || handled < ACK_EVERY) return;
      void commands.terminalAck(id, handled);
      handled = 0;
    };
    let typed = "";
    let sending = false;
    /** Sends input one request at a time, so it stays in order. */
    const send = async () => {
      if (id === null || sending) return;
      sending = true;
      while (typed && !disposed) {
        const data = typed;
        typed = "";
        await commands.terminalWrite(id, data).catch(() => {});
      }
      sending = false;
    };
    term.onData((data) => {
      typed += data;
      void send();
    });
    term.onResize(({ cols, rows }) => {
      if (id !== null) void commands.terminalResize(id, cols, rows).catch(() => {});
    });

    const channel = new Channel<TerminalEvent>();
    channel.onmessage = (event) => {
      if (disposed) return;
      if (event.kind === "output") {
        term.write(event.data, () => {
          handled += 1;
          ack();
        });
      } else if (event.code === 0) {
        onExit();
      } else {
        term.options.disableStdin = true;
        term.write(`
[Shell ended with code ${event.code}]
`);
      }
    };
    const { cols, rows } = term;
    try {
      const opened = await commands.terminalOpen(sessionId, shell, cols, rows, channel);
      if (disposed) {
        void commands.terminalClose(opened);
        return;
      }
      id = opened;
      cleanup.push(() => void commands.terminalClose(opened));
      ack();
      void send();
      if (term.cols !== cols || term.rows !== rows)
        void commands.terminalResize(opened, term.cols, term.rows).catch(() => {});
    } catch (err) {
      if (!disposed)
        term.write(`Could not start the shell: ${errorMessage(err)}
`);
    }
  };
  void start();

  return () => {
    disposed = true;
    cleanup.forEach((f) => f());
  };
}

interface Props {
  sessionId: number;
  /** Hiding the panel keeps the shell running. */
  visible: boolean;
  onHide: () => void;
  /** The shell ended, or the user closed it. */
  onClose: () => void;
}

/** A shell in the repository's folder, docked below the graph. */
export function TerminalPanel({ sessionId, visible, onHide, onClose }: Props) {
  const shells = useAsync("shells", () => commands.terminalShells());
  const [preferred, setPreferred] = useState(() => pref(SHELL_KEY));
  const [height, setHeight] = useState(() => Number(pref(HEIGHT_KEY)) || 260);
  const [restarts, setRestarts] = useState(0);
  const dock = useRef<HTMLElement>(null);
  const host = useRef<HTMLDivElement>(null);
  const shell = (shells.data?.find((s) => s.id === preferred) ?? shells.data?.[0])?.id;

  const close = useRef(onClose);
  useEffect(() => {
    close.current = onClose;
  });

  useEffect(() => {
    if (!shell || !host.current) return;
    return startTerminal(host.current, sessionId, shell, () => close.current());
  }, [sessionId, shell, restarts]);

  useEffect(() => {
    if (visible) host.current?.querySelector("textarea")?.focus();
  }, [visible]);

  const startResize = (e: ReactPointerEvent<HTMLDivElement>) => {
    e.preventDefault();
    const handle = e.currentTarget;
    handle.setPointerCapture(e.pointerId);
    const bottom = dock.current!.getBoundingClientRect().bottom;
    const max = dock.current!.parentElement!.clientHeight * 0.8;
    let next = height;
    const move = (ev: PointerEvent) => {
      next = Math.round(Math.max(MIN_HEIGHT, Math.min(max, bottom - ev.clientY)));
      setHeight(next);
    };
    const end = () => {
      handle.removeEventListener("pointermove", move);
      savePref(HEIGHT_KEY, String(next));
    };
    handle.addEventListener("pointermove", move);
    handle.addEventListener("lostpointercapture", end, { once: true });
  };

  return (
    <section
      ref={dock}
      className="terminal-dock"
      aria-label="Terminal"
      style={{ height, display: visible ? undefined : "none" }}
    >
      <div className="terminal-resize" title="Drag to resize" onPointerDown={startResize} />
      <header className="terminal-head">
        <select
          aria-label="Shell"
          title="Switching starts a new shell and ends this one"
          value={shell ?? ""}
          onChange={(e) => {
            setPreferred(e.currentTarget.value);
            savePref(SHELL_KEY, e.currentTarget.value);
          }}
        >
          {shells.data?.map((s) => (
            <option key={s.id} value={s.id}>
              {s.name}
            </option>
          ))}
        </select>
        <button
          title="End this shell and start a new one"
          onClick={() => setRestarts(restarts + 1)}
        >
          Restart
        </button>
        <span className="terminal-actions">
          <button title="Hide the terminal; the shell keeps running" onClick={onHide}>
            Hide
          </button>
          <button title="End the shell" onClick={onClose}>
            Close
          </button>
        </span>
      </header>
      {shells.error && <p className="error">{shells.error}</p>}
      {shells.data?.length === 0 && <p className="error">No shell was found.</p>}
      <div className="terminal-screen" ref={host} />
    </section>
  );
}
