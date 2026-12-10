import {
  defaultHighlightStyle,
  LanguageDescription,
  syntaxHighlighting,
} from "@codemirror/language";
import { languages } from "@codemirror/language-data";
import { MergeView, unifiedMergeView } from "@codemirror/merge";
import { Compartment, EditorState, Extension } from "@codemirror/state";
import { oneDarkHighlightStyle } from "@codemirror/theme-one-dark";
import { EditorView, lineNumbers } from "@codemirror/view";
import { useEffect, useRef } from "react";
import { formatSize, shortOid } from "../lib/format";
import type { BlobContent, FileDiff, SubmoduleChange } from "../lib/types";
import { useDark } from "../lib/useDark";

export type DiffLayout = "split" | "unified";

const editorTheme = EditorView.theme({
  "&": {
    height: "100%",
    backgroundColor: "var(--panel)",
    color: "var(--text)",
    fontSize: "12.5px",
  },
  ".cm-scroller": { fontFamily: '"Cascadia Mono", Consolas, monospace' },
  ".cm-gutters": {
    backgroundColor: "var(--panel)",
    color: "var(--muted)",
    borderRight: "1px solid var(--border)",
  },
});

function baseExtensions(language: Compartment, dark: boolean, label: string): Extension[] {
  return [
    lineNumbers(),
    EditorState.readOnly.of(true),
    EditorView.editable.of(false),
    EditorView.contentAttributes.of({ "aria-label": label }),
    language.of([]),
    syntaxHighlighting(dark ? oneDarkHighlightStyle : defaultHighlightStyle),
    editorTheme,
    EditorView.theme({}, { dark }),
  ];
}

/** Loads syntax highlighting for `path` into every view once it is available. */
function loadLanguage(path: string, language: Compartment, views: EditorView[]) {
  const desc = LanguageDescription.matchFilename(languages, path);
  desc?.load().then((support) => {
    for (const v of views) v.dispatch({ effects: language.reconfigure(support) });
  });
}

const textOf = (b: BlobContent) => (b.kind === "text" ? b.text : "");
const isTextual = (b: BlobContent) => b.kind === "text" || b.kind === "missing";
const collapse = { margin: 3, minSize: 6 };

export function DiffView({
  diff,
  path,
  layout,
}: {
  diff: FileDiff;
  path: string;
  layout: DiffLayout;
}) {
  const { old, new: next } = diff;
  if (old.kind === "submodule" || next.kind === "submodule") {
    const oid = (b: BlobContent) => (b.kind === "submodule" ? b.oid : null);
    return <SubmoduleMove old={oid(old)} new={oid(next)} />;
  }
  if (isTextual(old) && isTextual(next)) {
    return <TextDiff oldText={textOf(old)} newText={textOf(next)} path={path} layout={layout} />;
  }
  const lfs = old.kind === "lfsPointer" || next.kind === "lfsPointer";
  if (old.kind === "image" || next.kind === "image") {
    return (
      <div className="image-diff">
        <ImageSide label="Before" blob={old} />
        <ImageSide label="After" blob={next} />
      </div>
    );
  }
  return (
    <div className="placeholder">
      {lfs ? "LFS file not downloaded." : "Binary file not shown."} <BlobSize blob={old} /> →{" "}
      <BlobSize blob={next} />
    </div>
  );
}

export function SubmoduleMove({ old, new: next }: SubmoduleChange) {
  const commit = (oid: string) => <code title={oid}>{shortOid(oid)}</code>;
  return (
    <div className="placeholder">
      {old && next ? (
        <>
          Submodule moved from {commit(old)} to {commit(next)}
        </>
      ) : next ? (
        <>Submodule added at {commit(next)}</>
      ) : (
        old && <>Submodule removed (was at {commit(old)})</>
      )}
    </div>
  );
}

function BlobSize({ blob }: { blob: BlobContent }) {
  if (blob.kind === "missing") return <span>none</span>;
  if ("size" in blob) return <span>{formatSize(blob.size)}</span>;
  return <span>text</span>;
}

function ImageSide({ label, blob }: { label: string; blob: BlobContent }) {
  return (
    <figure>
      <figcaption>
        {label} · <BlobSize blob={blob} />
      </figcaption>
      {blob.kind === "image" ? (
        <img src={blob.dataUrl} alt={label} />
      ) : (
        <div className="placeholder">
          {blob.kind === "missing"
            ? "No file"
            : blob.kind === "lfsPointer"
              ? "Not downloaded from LFS"
              : "Not an image"}
        </div>
      )}
    </figure>
  );
}

function TextDiff({
  oldText,
  newText,
  path,
  layout,
}: {
  oldText: string;
  newText: string;
  path: string;
  layout: DiffLayout;
}) {
  const host = useRef<HTMLDivElement>(null);
  const dark = useDark();

  useEffect(() => {
    const parent = host.current;
    if (!parent) return;
    const language = new Compartment();
    if (layout === "split") {
      const view = new MergeView({
        a: { doc: oldText, extensions: baseExtensions(language, dark, `${path} before`) },
        b: { doc: newText, extensions: baseExtensions(language, dark, `${path} after`) },
        parent,
        collapseUnchanged: collapse,
        gutter: true,
      });
      loadLanguage(path, language, [view.a, view.b]);
      return () => view.destroy();
    }
    const view = new EditorView({
      parent,
      state: EditorState.create({
        doc: newText,
        extensions: [
          baseExtensions(language, dark, path),
          unifiedMergeView({
            original: oldText,
            mergeControls: false,
            collapseUnchanged: collapse,
          }),
        ],
      }),
    });
    loadLanguage(path, language, [view]);
    return () => view.destroy();
  }, [oldText, newText, path, layout, dark]);

  return <div className="code-host" ref={host} />;
}

/** A read-only file at one commit. */
export function CodeView({ text, path }: { text: string; path: string }) {
  const host = useRef<HTMLDivElement>(null);
  const dark = useDark();
  useEffect(() => {
    const parent = host.current;
    if (!parent) return;
    const language = new Compartment();
    const view = new EditorView({
      parent,
      state: EditorState.create({ doc: text, extensions: baseExtensions(language, dark, path) }),
    });
    loadLanguage(path, language, [view]);
    return () => view.destroy();
  }, [text, path, dark]);
  return <div className="code-host" ref={host} />;
}

export function BlobView({ blob, path }: { blob: BlobContent; path: string }) {
  switch (blob.kind) {
    case "text":
      return <CodeView text={blob.text} path={path} />;
    case "image":
      return (
        <div className="image-diff">
          <ImageSide label="File" blob={blob} />
        </div>
      );
    case "submodule":
      return (
        <div className="placeholder">
          Submodule at <code title={blob.oid}>{shortOid(blob.oid)}</code>
        </div>
      );
    case "missing":
      return <div className="placeholder">The file does not exist in this commit.</div>;
    case "lfsPointer":
      return <div className="placeholder">LFS file not downloaded ({formatSize(blob.size)})</div>;
    case "binary":
      return <div className="placeholder">Binary file ({formatSize(blob.size)})</div>;
    case "tooLarge":
      return <div className="placeholder">File too large to show ({formatSize(blob.size)})</div>;
  }
}
