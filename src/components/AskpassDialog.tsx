import { FormEvent, useEffect, useState } from "react";
import { commands, events, type AskpassPrompt } from "../bindings";

/** Answers git's and ssh's credential prompts, one at a time. */
export function AskpassDialog() {
  const [queue, setQueue] = useState<AskpassPrompt[]>([]);
  const [value, setValue] = useState("");

  useEffect(() => {
    const prompt = events.askpassPrompt.listen(({ payload }) =>
      setQueue((q) => (q.some((p) => p.id === payload.id) ? q : [...q, payload])),
    );
    const closed = events.askpassClosed.listen(({ payload }) =>
      setQueue((q) => q.filter((p) => p.id !== payload.id)),
    );
    return () => {
      void prompt.then((f) => f());
      void closed.then((f) => f());
    };
  }, []);

  const current = queue[0];
  if (!current) return null;

  const answer = (text: string | null) => {
    void commands.askpassReply(current.id, text);
    setQueue((q) => q.slice(1));
    setValue("");
  };
  const submit = (e: FormEvent) => {
    e.preventDefault();
    answer(value);
  };

  return (
    <div className="modal-backdrop">
      <form
        key={current.id}
        className="modal"
        role="dialog"
        aria-label="Authentication"
        onSubmit={submit}
        onKeyDown={(e) => e.key === "Escape" && answer(null)}
      >
        <h3>Authentication</h3>
        <p className="askpass-prompt">{current.prompt.trim()}</p>
        {current.kind !== "confirm" && (
          <input
            autoFocus
            type={current.kind === "secret" ? "password" : "text"}
            value={value}
            onChange={(e) => setValue(e.currentTarget.value)}
            spellCheck={false}
            autoComplete="off"
          />
        )}
        <div className="modal-actions">
          <button type="button" onClick={() => answer(null)}>
            Cancel
          </button>
          {current.kind === "confirm" ? (
            <>
              <button type="button" onClick={() => answer("no")}>
                No
              </button>
              <button type="button" className="primary" onClick={() => answer("yes")}>
                Yes
              </button>
            </>
          ) : (
            <button type="submit" className="primary">
              OK
            </button>
          )}
        </div>
      </form>
    </div>
  );
}
