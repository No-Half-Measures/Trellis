import { FormEvent, KeyboardEvent, useEffect, useState } from "react";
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

const onEscape = (cancel: () => void) => (e: KeyboardEvent) => {
  if (e.key === "Escape") {
    e.preventDefault();
    cancel();
  }
};

function TodoEditor({ content, onDone }: EditorProps) {
  const [todo] = useState(() => parseTodo(content));
  const [lines, setLines] = useState<TodoLine[]>(todo.lines);
  const reorder = canReorder(lines);
  const problem = todoProblem(lines);

  const replace = (i: number, line: TodoLine) =>
    setLines((ls) => ls.map((l, j) => (j === i ? line : l)));
  const move = (i: number, by: number) =>
    setLines((ls) => {
      const j = i + by;
      if (j < 0 || j >= ls.length) return ls;
      const next = [...ls];
      [next[i], next[j]] = [next[j], next[i]];
      return next;
    });

  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (!problem) onDone(serializeTodo(lines));
  };

  return (
    <div className="modal-backdrop">
      <form
        className="modal todo-editor"
        role="dialog"
        aria-label="Interactive rebase"
        onSubmit={submit}
        onKeyDown={onEscape(() => onDone(null))}
      >
        <h3>Interactive rebase</h3>
        <p className="muted">
          {todo.comments[0] ?? ""}
          {todo.comments[0] ? ". " : ""}
          Commits are applied top to bottom.
          {!reorder && " The order is fixed because merges are kept."}
        </p>
        <ol className="todo-list">
          {lines.map((l, i) =>
            l.kind === "commit" ? (
              <li key={`${l.oid}-${i}`} className={`todo-row todo-${l.action}`}>
                <select
                  aria-label={`Action for ${l.oid}`}
                  value={l.action}
                  autoFocus={i === 0}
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
                      aria-label="Move up"
                      title="Move up"
                      disabled={i === 0}
                      onClick={() => move(i, -1)}
                    >
                      ↑
                    </button>
                    <button
                      type="button"
                      aria-label="Move down"
                      title="Move down"
                      disabled={i === lines.length - 1}
                      onClick={() => move(i, 1)}
                    >
                      ↓
                    </button>
                  </span>
                )}
              </li>
            ) : (
              <li key={`other-${i}`} className="todo-row todo-other">
                <code>{l.line}</code>
              </li>
            ),
          )}
        </ol>
        <p className="muted todo-help">
          reword: edit the message · edit: stop to amend · squash: combine with the previous commit
          and its message · fixup: combine, keeping the previous message · drop: remove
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
    </div>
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
    <div className="modal-backdrop">
      <form
        className="modal message-editor"
        role="dialog"
        aria-label="Commit message"
        onSubmit={submit}
        onKeyDown={onEscape(() => onDone(null))}
      >
        <h3>Commit message</h3>
        <textarea
          autoFocus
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
    </div>
  );
}
