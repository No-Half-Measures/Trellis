import { commands } from "../bindings";
import { fullDate, initials, personColor, relativeTime, shortOid } from "../lib/format";
import type { CommitDetails, CommitStats } from "../lib/types";
import { ChangedFiles, type FileListProps } from "./ChangedFiles";
import { useAsync } from "../lib/useAsync";
import { AiToolLogo } from "./AiToolLogo";
import { ToolbarIcon } from "./ToolbarIcon";

interface Props extends FileListProps {
  oid: string;
  refs: { name: string; kind: "local" | "remote" | "tag"; isHead: boolean }[];
  onSelectOid: (oid: string) => void;
}

export function CommitPanel({ sessionId, oid, refs, onSelectOid, ...list }: Props) {
  const { data, error, loading } = useAsync<CommitDetails>(`${sessionId}:${oid}`, () =>
    commands.commitDetails(sessionId, oid),
  );
  // Loaded separately: counting lines can take a while on large commits.
  const stats = useAsync<CommitStats>(`${sessionId}:${oid}:stats`, () =>
    commands.commitStats(sessionId, oid),
  );
  if (error) return <p className="error">{error}</p>;
  if (loading || !data) return <p className="hint">Loading…</p>;

  const { author, committer } = data;
  const samePerson = author.email.toLowerCase() === committer.email.toLowerCase();
  const authored = relativeTime(author.time);
  const committed = relativeTime(committer.time);
  const showCommitter = !samePerson || committed !== authored;
  const dateTitle = showCommitter
    ? `Authored ${fullDate(author.time)}\nCommitted ${fullDate(committer.time)}`
    : fullDate(author.time);

  return (
    <div className="commit-panel">
      <div className="commit-sha muted">
        <ToolbarIcon name="commit" />
        <code>{shortOid(data.oid)}</code>
        <button
          title="Copy full SHA"
          aria-label="Copy full SHA"
          onClick={() => navigator.clipboard?.writeText(data.oid)}
        >
          <ToolbarIcon name="clipboard" />
        </button>
        {refs.length > 0 && (
          <div className="ref-badges">
            {refs.map(({ name, kind, isHead }) => (
              <span
                key={`${kind}:${name}`}
                className={`ref-badge${isHead ? " head" : ""}`}
                title={name}
              >
                <ToolbarIcon name={kind === "tag" ? "tag" : "branch"} />
                <span className="ref-name">{name}</span>
              </span>
            ))}
          </div>
        )}
      </div>
      <h3 className="commit-summary">{data.summary}</h3>
      {data.body && <pre className="commit-body">{data.body}</pre>}

      <hr className="commit-divider" />
      <div className="commit-person">
        <span
          className="avatar large"
          aria-hidden
          style={{ background: personColor(author.email) }}
        >
          {initials(author.name)}
        </span>
        <div>
          <div>
            <strong>{author.name}</strong> <span className="muted">{author.email}</span>
          </div>
          <div className="muted" title={dateTitle}>
            Authored {authored} · {fullDate(author.time)}
            {showCommitter && " · committed"}
            {!samePerson && ` by ${committer.name}`}
            {committed !== authored && ` ${committed}`}
          </div>
        </div>
      </div>

      {data.coAuthors.map(({ name, email, tool }) => (
        <div className="commit-coauthor" key={email}>
          {tool ? (
            <AiToolLogo tool={tool} size={14} />
          ) : (
            <span className="avatar" aria-hidden style={{ background: personColor(email) }}>
              {initials(name)}
            </span>
          )}
          <span>
            Co-authored by <strong>{name}</strong> <span className="muted">{email}</span>
          </span>
        </div>
      ))}

      {data.parents.length > 0 && (
        <>
          <hr className="commit-divider" />
          <div className="muted">
            {data.parents.length > 1 ? "Parents" : "Parent"}{" "}
            {data.parents.map((p) => (
              <button key={p} className="link mono" onClick={() => onSelectOid(p)}>
                {shortOid(p)}
              </button>
            ))}
          </div>
        </>
      )}

      <hr className="commit-divider" />
      <ChangedFiles
        {...list}
        sessionId={sessionId}
        changes={data.files}
        stats={stats.data}
        merge={data.parents.length > 1}
      />
    </div>
  );
}
