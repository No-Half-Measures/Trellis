import { useId, useLayoutEffect, useRef, type RefObject } from "react";
import { compareSide, type CompareSide } from "../lib/repoActions";
import type { RefList } from "../lib/types";
import type { Compare, useComparison } from "../lib/useComparison";
import { ChangedFiles, type FileListProps } from "./ChangedFiles";

interface Props extends FileListProps {
  compare: Compare;
  result: ReturnType<typeof useComparison>;
  refs?: RefList;
  fromInput: RefObject<HTMLInputElement | null>;
  onChange: (next: Compare | null) => void;
}

const WORKING = "Working tree";

function Revision({
  label,
  side,
  options,
  inputRef,
  onApply,
}: {
  label: "From" | "To";
  side: CompareSide | null;
  options: CompareSide[];
  inputRef: RefObject<HTMLInputElement | null>;
  onApply: (value: CompareSide | null) => void;
}) {
  const id = useId();
  const current = side?.label ?? WORKING;
  useLayoutEffect(() => {
    if (inputRef.current) inputRef.current.value = current;
  }, [current, inputRef]);

  const apply = (input: HTMLInputElement) => {
    const value = input.value.trim();
    if (!value || value === current) {
      input.value = current;
      return;
    }
    const next =
      label === "To" && value.toLowerCase() === WORKING.toLowerCase()
        ? null
        : (options.find((o) => o.label === value) ?? { rev: value, label: value });
    input.value = next?.label ?? WORKING;
    onApply(next);
  };
  return (
    <label className="compare-side">
      {label}
      <input
        ref={inputRef}
        list={id}
        spellCheck={false}
        onBlur={(e) => apply(e.currentTarget)}
        onChange={(e) => {
          const event = e.nativeEvent as InputEvent;
          if (
            event.inputType === "insertReplacementText" ||
            (!event.inputType &&
              (options.some((o) => o.label === e.currentTarget.value) ||
                e.currentTarget.value === WORKING))
          )
            apply(e.currentTarget);
        }}
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            e.stopPropagation();
            e.currentTarget.value = current;
          }
          if (e.key === "Enter" && !e.nativeEvent.isComposing) {
            e.preventDefault();
            apply(e.currentTarget);
          }
        }}
      />
      <datalist id={id}>
        {label === "To" && <option value={WORKING} />}
        {options.map((o) => (
          <option key={o.rev} value={o.label} />
        ))}
      </datalist>
    </label>
  );
}

export function ComparePanel({ compare, result, refs, fromInput, onChange, ...list }: Props) {
  const toInput = useRef<HTMLInputElement>(null);
  const { from, to, sinceSplit } = compare;
  const { data, error, stats, statsError } = result;
  const options = refs ? [...refs.local, ...refs.remote, ...refs.tags].map(compareSide) : [];
  const display = (side: CompareSide | null) =>
    side?.rev === "HEAD" ? { rev: "HEAD", label: refs?.headBranch ?? "HEAD" } : side;
  const commits = (n: number) => n + " commit" + (n === 1 ? "" : "s");
  const counts =
    data &&
    [
      data.ahead && commits(data.ahead) + " ahead",
      data.behind && (data.ahead ? data.behind : commits(data.behind)) + " behind",
    ]
      .filter(Boolean)
      .join(" · ");
  return (
    <div className="commit-panel compare-panel">
      <div className="compare-heading">
        <h3>Compare</h3>
        <button
          aria-label="Close comparison"
          title="Close comparison (Esc)"
          onClick={() => onChange(null)}
        >
          ×
        </button>
      </div>
      <div className="compare-fields">
        <Revision
          label="From"
          side={display(from)}
          options={options}
          inputRef={fromInput}
          onApply={(side) => side && onChange({ from: side, to, sinceSplit: false })}
        />
        <Revision
          label="To"
          inputRef={toInput}
          side={display(to)}
          options={options}
          onApply={(side) => onChange({ from, to: side, sinceSplit: false })}
        />
        <button
          aria-label="Swap From and To"
          title="Swap From and To"
          disabled={!to}
          onClick={() => to && onChange({ from: to, to: from, sinceSplit })}
        >
          ⇅
        </button>
      </div>
      {error && <p className="error">{error}</p>}
      {!error && !data && <p className="hint">Loading…</p>}
      {counts && (
        <p
          className="muted"
          title={
            "Ahead counts commits only in To. Behind counts commits only in From." +
            (to ? "" : " To uses HEAD for these counts.")
          }
        >
          {counts}
        </p>
      )}
      {data?.mergeBase && data.behind > 0 && (
        <label title="Hides changes made only in From after the two diverged.">
          <input
            type="checkbox"
            checked={sinceSplit}
            onChange={(e) => onChange({ ...compare, sinceSplit: e.currentTarget.checked })}
          />{" "}
          Only changes since they split
        </label>
      )}
      {statsError && <p className="error">{statsError}</p>}
      {data &&
        (data.files.length === 0 ? (
          <p className="hint">No differences.</p>
        ) : (
          <>
            <hr className="commit-divider" />
            <ChangedFiles {...list} changes={data.files} stats={stats} workingTree={to === null} />
          </>
        ))}
    </div>
  );
}
