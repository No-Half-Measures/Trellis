import { FormEvent, useEffect, useRef, useState, type KeyboardEvent } from "react";
import { commands, events, type EditRequest } from "../bindings";
import {
  canReorder,
  parseTodo,
  serializeTodo,
  splitMessage,
  todoProblem,
  TODO_ACTIONS,
  type TodoLine,
} from "../lib/todo";
import { Modal } from "./Modal";

/** Shows what git opened its editor for (a rebase todo list or a message). */
export function EditorDialog() {
  const [queue, setQueue] = useState<EditRequest[]>([]);

  useEffect(() => {
    const edit = events.editRequest.listen(({ payload }) =>
      setQueue((q) => (q.some((r) => r.id === payload.id) ? q : [...q, payload])),
    );
    const closed = events.helperClosed.listen(({ payload }) =>
      setQueue((q) => q.filter((r) => r.id !== payload.id)),
    );
    return () => {
      void edit.then((f) => f());
      void closed.then((f) => f());
    };
  }, []);

  const current = queue[0];
  if (!current) return null;

  const answer = (text: string | null) => {
    void commands.helperReply(current.id, text);
    setQueue((q) => q.slice(1));
  };
  return current.purpose === "todo" ? (
    <TodoEditor key={current.id} content={current.content} onDone={answer} />
  ) : (
    <MessageEditor key={current.id} content={current.content} onDone={answer} />
  );
}

interface EditorProps {
  content: string;
  /** The new file content, or null to cancel. */
  onDone: (text: string | null) => void;
}

const todoMime = "application/x-trellis-todo";
type EditorLine = TodoLine & { id: number };

function TodoEditor({ content, onDone }: EditorProps) {
  const [todo] = useState(() => parseTodo(content));
  const [lines, setLines] = useState<EditorLine[]>(() => todo.lines.map((l, id) => ({ ...l, id })));
  const [focused, setFocused] = useState(() => todo.lines.findIndex((l) => l.kind === "commit"));
  const list = useRef<HTMLOListElement>(null);
  const [landing, setLanding] = useState<{ row: number; after: boolean } | null>(null);
  const initialFocus = useRef(true);
  const reorder = canReorder(lines);
  const problem = todoProblem(lines);

  const replace = (i: number, line: EditorLine) =>
    setLines((ls) => ls.map((l, j) => (j === i ? line : l)));
  const focus = (id: number) =>
    list.current?.querySelector<HTMLElement>(`[data-line="${id}"]`)?.focus();
  const move = (i: number, j: number) => {
    if (!reorder || i < 0 || i >= lines.length || j < 0 || j >= lines.length) return;
    const next = [...lines];
    const [line] = next.splice(i, 1);
    next.splice(j, 0, line);
    setLines(next);
    requestAnimationFrame(() => focus(line.id));
  };
  const onKey = (e: KeyboardEvent<HTMLLIElement>, i: number) => {
    if (e.ctrlKey || e.metaKey) return;
    const line = lines[i];
    const action = TODO_ACTIONS.find((a) => a[0] === e.key.toLowerCase());
    if (!e.altKey && action && line.kind === "commit") {
      e.preventDefault();
      replace(i, { ...line, action });
      return;
    }
    const by = e.key === "ArrowUp" ? -1 : e.key === "ArrowDown" ? 1 : 0;
    if (!by || (!e.altKey && e.target instanceof HTMLSelectElement)) return;
    e.preventDefault();
    if (e.altKey) return move(i, i + by);
    let j = i + by;
    while (lines[j]?.kind === "other") j += by;
    if (lines[j]) focus(lines[j].id);
  };

  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (!problem) onDone(serializeTodo(lines));
  };

  return (
    <Modal label="Interactive rebase" className="todo-editor" onClose={() => onDone(null)} sticky>
      <form onSubmit={submit}>
        <h3>Interactive rebase</h3>
        <p className="muted">
          {todo.comments[0] ?? ""}
          {todo.comments[0] ? ". " : ""}
          Commits are applied top to bottom.
          {!reorder && " The order is fixed because merges are kept."}
        </p>
        <ol
          className="todo-list"
          ref={list}
          onDragEnd={() => setLanding(null)}
          onDragLeave={(e) => {
            if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setLanding(null);
          }}
        >
          {lines.map((l, i) =>
            l.kind === "commit" ? (
              <li
                key={l.id}
                data-line={l.id}
                className={`todo-row todo-${l.action}`}
                ref={(node) => {
                  if (node && initialFocus.current) {
                    initialFocus.current = false;
                    node.focus();
                  }
                }}
                tabIndex={focused === l.id ? 0 : -1}
                onFocus={() => setFocused(l.id)}
                aria-keyshortcuts={
                  reorder
                    ? "P R E S F D ArrowUp ArrowDown Alt+ArrowUp Alt+ArrowDown"
                    : "P R E S F D ArrowUp ArrowDown"
                }
                onKeyDown={(e) => onKey(e, i)}
                draggable={reorder}
                data-landing={landing?.row === i ? (landing.after ? "after" : "before") : undefined}
                onDragStart={(e) => {
                  if (!reorder) return;
                  e.dataTransfer.setData(todoMime, String(l.id));
                  e.dataTransfer.effectAllowed = "move";
                }}
                onDragOver={(e) => {
                  if (!reorder || !e.dataTransfer.types.includes(todoMime)) return;
                  e.preventDefault();
                  e.dataTransfer.dropEffect = "move";
                  const box = e.currentTarget.getBoundingClientRect();
                  const after = e.clientY >= box.top + box.height / 2;
                  if (landing?.row !== i || landing.after !== after) setLanding({ row: i, after });
                }}
                onDrop={(e) => {
                  if (!reorder || landing?.row !== i || !e.dataTransfer.types.includes(todoMime))
                    return;
                  e.preventDefault();
                  const id = Number(e.dataTransfer.getData(todoMime));
                  const from = lines.findIndex((line) => line.id === id);
                  const to = landing.after ? i + 1 : i;
                  move(from, to > from ? to - 1 : to);
                  setLanding(null);
                }}
              >
                <select
                  aria-label={`Action for ${l.oid}`}
                  value={l.action}
                  tabIndex={focused === l.id ? 0 : -1}
                  onChange={(e) =>
                    replace(i, {
                      ...l,
                      action: e.currentTarget.value as (typeof TODO_ACTIONS)[number],
                    })
                  }
                >
                  {TODO_ACTIONS.map((a) => (
                    <option key={a} value={a}>
                      {a}
                    </option>
                  ))}
                </select>
                <code className="todo-oid">{l.oid.slice(0, 7)}</code>
                <span className="todo-subject">{l.rest.replace(/^#\s*/, "")}</span>
                {reorder && (
                  <span className="todo-move">
                    <button
                      type="button"
                      tabIndex={focused === l.id ? 0 : -1}
                      aria-label="Move up"
                      title="Move up"
                      disabled={i === 0}
                      onClick={() => move(i, i - 1)}
                    >
                      ↑
                    </button>
                    <button
                      type="button"
                      tabIndex={focused === l.id ? 0 : -1}
                      aria-label="Move down"
                      title="Move down"
                      disabled={i === lines.length - 1}
                      onClick={() => move(i, i + 1)}
                    >
                      ↓
                    </button>
                  </span>
                )}
              </li>
            ) : (
              <li key={l.id} className="todo-row todo-other">
                <code>{l.line}</code>
              </li>
            ),
          )}
        </ol>
        <p className="muted todo-help">
          reword: edit the message · edit: stop to amend · squash: combine with the previous commit
          and its message · fixup: combine, keeping the previous message · drop: remove
          <br />
          Keys: P R E S F D set the action
          {reorder ? ", Alt+↑/↓ moves the commit. You can also drag it." : "."}
        </p>
        {problem && <p className="error-text">{problem}</p>}
        <div className="modal-actions">
          <button type="button" onClick={() => onDone(null)}>
            Cancel
          </button>
          <button type="submit" className="primary" disabled={problem !== null}>
            Start rebase
          </button>
        </div>
      </form>
    </Modal>
  );
}

function MessageEditor({ content, onDone }: EditorProps) {
  const [parts] = useState(() => splitMessage(content));
  const [message, setMessage] = useState(parts.message);
  const valid = message.trim() !== "";

  const submit = (e?: FormEvent) => {
    e?.preventDefault();
    if (valid) onDone(`${message.trim()}\n`);
  };

  return (
    <Modal label="Commit message" className="message-editor" onClose={() => onDone(null)} sticky>
      <form onSubmit={submit}>
        <h3>Commit message</h3>
        <textarea
          autoFocus
          aria-label="Commit message"
          rows={8}
          value={message}
          spellCheck={false}
          onChange={(e) => setMessage(e.currentTarget.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && e.ctrlKey) submit();
          }}
        />
        {parts.comments.some((c) => c.trim() !== "") && (
          <pre className="message-notes">{parts.comments.join("\n").trim()}</pre>
        )}
        <div className="modal-actions">
          <button type="button" onClick={() => onDone(null)}>
            Cancel
          </button>
          <button type="submit" className="primary" disabled={!valid}>
            Save
          </button>
        </div>
      </form>
    </Modal>
  );
}
