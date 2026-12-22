use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::process::Stdio;

use gix::ObjectId;
use gix::bstr::ByteSlice;
use gix::revision::walk::Sorting;
use serde::{Deserialize, Serialize};

use crate::cli::Git;
use crate::coauthor::{AiTool, co_authors};
use crate::error::{Error, Result};
use crate::refs::ResolvedRefs;

/// Which refs the graph is built from.
#[derive(Debug, Clone, Default, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", default)]
pub struct GraphOptions {
    /// Full ref names to leave out.
    pub hidden_refs: Vec<String>,
    /// When non-empty, show only these full ref names.
    pub solo_refs: Vec<String>,
    pub hide_remotes: bool,
    pub hide_tags: bool,
    pub hide_stashes: bool,
}

#[derive(Debug, Clone, Copy, Serialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RefKind {
    Head,
    Local,
    Remote,
    Tag,
    Stash,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RefLabel {
    pub name: String,
    pub full_name: String,
    pub kind: RefKind,
    /// The branch HEAD points at.
    pub is_head: bool,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct GraphSummary {
    /// Increases with each load in a session.
    pub generation: u32,
    pub total_rows: u32,
    pub max_cols: u16,
    pub head_row: Option<u32>,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct GraphEdge {
    /// `true`: from the row's top into the node; `false`: from the node to the row's bottom.
    pub incoming: bool,
    pub col: u16,
    pub color: u8,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct GraphRow {
    pub row: u32,
    pub oid: String,
    pub summary: String,
    pub author_name: String,
    pub author_email: String,
    pub ai_tools: Vec<AiTool>,
    /// Seconds since the Unix epoch.
    #[specta(type = i32)]
    pub time: i64,
    pub parent_count: u32,
    pub col: u16,
    pub color: u8,
    pub edges: Vec<GraphEdge>,
    /// Lanes passing through as `[col, color]`.
    pub passes: Vec<(u16, u8)>,
    pub refs: Vec<RefLabel>,
    pub is_stash: bool,
}

pub struct CommitGraph {
    tips: Vec<ObjectId>,
    oids: Vec<ObjectId>,
    parent_counts: Vec<u32>,
    layout: graph::Layout,
    rows: HashMap<ObjectId, u32>,
    labels: HashMap<u32, Vec<RefLabel>>,
    stash_rows: Vec<u32>,
    head_row: Option<u32>,
}

impl CommitGraph {
    pub(crate) fn load(
        repo: &gix::Repository,
        refs: &ResolvedRefs,
        opts: &GraphOptions,
    ) -> Result<Self> {
        let list = &refs.list;
        let included = |full: &str, hidden_kind: bool| {
            if opts.solo_refs.is_empty() {
                !hidden_kind && !opts.hidden_refs.iter().any(|h| h == full)
            } else {
                opts.solo_refs.iter().any(|s| s == full)
            }
        };

        let mut tips = Vec::new();
        let mut labels_by_oid: HashMap<ObjectId, Vec<RefLabel>> = HashMap::new();
        let head_full = list.head_branch.as_ref().map(|b| format!("refs/heads/{b}"));
        let groups = [
            (&list.local, &refs.local, RefKind::Local, false),
            (
                &list.remote,
                &refs.remote,
                RefKind::Remote,
                opts.hide_remotes,
            ),
            (&list.tags, &refs.tags, RefKind::Tag, opts.hide_tags),
        ];
        for (named, ids, kind, hidden_kind) in groups {
            for (r, id) in named.iter().zip(ids) {
                if !included(&r.full_name, hidden_kind) {
                    continue;
                }
                tips.push(*id);
                labels_by_oid.entry(*id).or_default().push(RefLabel {
                    name: r.name.clone(),
                    full_name: r.full_name.clone(),
                    kind,
                    is_head: head_full.as_deref() == Some(r.full_name.as_str()),
                });
            }
        }
        if let Some(head) = refs.head {
            let detached = list.head_branch.is_none();
            if opts.solo_refs.is_empty() || detached {
                tips.push(head);
            }
            if detached {
                labels_by_oid.entry(head).or_default().insert(
                    0,
                    RefLabel {
                        name: "HEAD".into(),
                        full_name: "HEAD".into(),
                        kind: RefKind::Head,
                        is_head: true,
                    },
                );
            }
        }

        // Walk in topological order, using the commit-graph file when present.
        let mut order: Vec<(ObjectId, Vec<ObjectId>)> = Vec::new();
        if !tips.is_empty() {
            let walk = repo
                .rev_walk(tips.iter().copied())
                .sorting(Sorting::DateOrder)
                .use_commit_graph(true)
                .all()
                .map_err(Error::gix)?;
            for info in walk {
                let info = info.map_err(Error::gix)?;
                order.push((info.id, info.parent_ids.iter().copied().collect()));
            }
        }

        // Stashes sit directly above the commit they were made on, with only
        // that commit as parent; their index and untracked commits are noise.
        let mut stashes_by_base: HashMap<ObjectId, Vec<(usize, ObjectId)>> = HashMap::new();
        if !opts.hide_stashes && opts.solo_refs.is_empty() {
            for (i, (stash, base)) in refs.stashes.iter().enumerate() {
                stashes_by_base.entry(*base).or_default().push((i, *stash));
            }
        }
        let mut oids = Vec::with_capacity(order.len());
        let mut parent_oids = Vec::with_capacity(order.len());
        let mut stash_rows = Vec::new();
        let mut labels = HashMap::new();
        for (oid, parents) in order {
            for (i, stash) in stashes_by_base.remove(&oid).unwrap_or_default() {
                let row = oids.len() as u32;
                stash_rows.push(row);
                labels.insert(
                    row,
                    vec![RefLabel {
                        name: format!("stash@{{{i}}}"),
                        full_name: format!("stash@{{{i}}}"),
                        kind: RefKind::Stash,
                        is_head: false,
                    }],
                );
                oids.push(stash);
                parent_oids.push(vec![oid]);
            }
            if let Some(l) = labels_by_oid.remove(&oid) {
                labels.insert(oids.len() as u32, l);
            }
            oids.push(oid);
            parent_oids.push(parents);
        }

        let rows: HashMap<ObjectId, u32> = oids
            .iter()
            .enumerate()
            .map(|(i, oid)| (*oid, i as u32))
            .collect();
        let parent_rows: Vec<Vec<u32>> = parent_oids
            .iter()
            .map(|ps| ps.iter().filter_map(|p| rows.get(p).copied()).collect())
            .collect();
        let parent_counts = parent_oids.iter().map(|p| p.len() as u32).collect();
        let layout = graph::layout(&parent_rows);
        // A stash shares its commit id with nothing else, so look HEAD up by id.
        let head_row = refs.head.and_then(|h| rows.get(&h).copied());

        Ok(Self {
            tips,
            oids,
            parent_counts,
            layout,
            rows,
            labels,
            stash_rows,
            head_row,
        })
    }

    pub fn summary(&self, generation: u32) -> GraphSummary {
        GraphSummary {
            generation,
            total_rows: self.oids.len() as u32,
            max_cols: self.layout.max_cols(),
            head_row: self.head_row,
        }
    }

    pub fn row_of(&self, oid: &str) -> Option<u32> {
        self.rows.get(&oid.parse::<ObjectId>().ok()?).copied()
    }

    pub(crate) fn rows(
        &self,
        repo: &gix::Repository,
        start: u32,
        count: u32,
    ) -> Result<Vec<GraphRow>> {
        let start = start as usize;
        let end = (start + count as usize).min(self.oids.len());
        if start >= end {
            return Ok(Vec::new());
        }
        let passes = self.layout.passes(start, end);
        (start..end)
            .zip(passes)
            .map(|(row, passes)| {
                let oid = self.oids[row];
                let commit = repo.find_commit(oid).map_err(Error::gix)?;
                let author = commit.author().map_err(Error::gix)?.trim();
                let message = commit.message_raw().map_err(Error::gix)?;
                let summary = gix::objs::commit::MessageRef::from_bytes(message)
                    .summary()
                    .to_string();
                let mut ai_tools = Vec::new();
                for tool in co_authors(&message.to_str_lossy())
                    .into_iter()
                    .filter_map(|a| a.tool)
                {
                    if !ai_tools.contains(&tool) {
                        ai_tools.push(tool);
                    }
                }
                let node = self.layout.node(row);
                Ok(GraphRow {
                    row: row as u32,
                    oid: oid.to_string(),
                    summary,
                    author_name: author.name.to_string(),
                    author_email: author.email.to_string(),
                    ai_tools,
                    time: author.seconds(),
                    parent_count: self.parent_counts[row],
                    col: node.col,
                    color: node.color,
                    edges: self
                        .layout
                        .edges(row)
                        .iter()
                        .map(|e| GraphEdge {
                            incoming: e.kind == graph::EdgeKind::In,
                            col: e.col,
                            color: e.color,
                        })
                        .collect(),
                    passes: passes.iter().map(|p| (p.col, p.color)).collect(),
                    refs: self.labels.get(&(row as u32)).cloned().unwrap_or_default(),
                    is_stash: self.stash_rows.binary_search(&(row as u32)).is_ok(),
                })
            })
            .collect()
    }

    /// Row indices matching `query`, in graph order, at most `limit` of them.
    pub(crate) fn search(
        &self,
        repo: &gix::Repository,
        git: &Git,
        dir: &Path,
        query: &str,
        limit: usize,
    ) -> Result<Vec<u32>> {
        let q = Query::parse(query);
        let me =
            q.me.then(|| {
                let out = git.run(dir, ["config", "user.email"]).ok()?;
                Some(String::from_utf8_lossy(&out.stdout).trim().to_lowercase())
            })
            .flatten();
        if q.me && me.is_none() {
            return Ok(Vec::new()); // `@me` cannot match without a configured user.email.
        }

        let candidates: Option<std::collections::HashSet<ObjectId>> =
            if q.file.is_some() || q.change.is_some() {
                Some(self.cli_filter(git, dir, &q)?)
            } else {
                None
            };

        let mut out = Vec::new();
        for (row, oid) in self.oids.iter().enumerate() {
            if out.len() >= limit {
                break;
            }
            if candidates.as_ref().is_some_and(|c| !c.contains(oid)) {
                continue;
            }
            if !q.needs_commit() {
                out.push(row as u32);
                continue;
            }
            let hex = oid.to_string();
            if q.commits.iter().any(|c| !hex.starts_with(c.as_str())) {
                continue;
            }
            let commit = repo.find_commit(*oid).map_err(Error::gix)?;
            let author = commit.author().map_err(Error::gix)?;
            let name = author.name.to_string().to_lowercase();
            let email = author.email.to_string().to_lowercase();
            let time = author.seconds();
            let message = commit.message_raw_sloppy().to_string().to_lowercase();
            let ok = q
                .authors
                .iter()
                .all(|a| name.contains(a) || email.contains(a))
                && me.as_ref().is_none_or(|m| email.trim() == m)
                && q.messages.iter().all(|m| message.contains(m))
                && q.before.is_none_or(|b| time < b)
                && q.after.is_none_or(|a| time >= a)
                && q.words.iter().all(|w| {
                    message.contains(w)
                        || name.contains(w)
                        || email.contains(w)
                        || hex.starts_with(w)
                });
            if ok {
                out.push(row as u32);
            }
        }
        Ok(out)
    }

    /// Commits touching `file:` paths or adding/removing `change:` text, via `git log`.
    fn cli_filter(
        &self,
        git: &Git,
        dir: &Path,
        q: &Query,
    ) -> Result<std::collections::HashSet<ObjectId>> {
        // Walk from this graph's tips, fed on stdin to avoid command-line limits.
        let mut args = vec!["log".to_owned(), "--format=%H".into(), "--stdin".into()];
        if let Some(change) = &q.change {
            args.push(format!("-S{change}"));
        }
        args.push("--".into());
        args.extend(q.file.iter().cloned());

        let mut child = git
            .command(dir)
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let mut stdin = child.stdin.take().expect("piped stdin");
        let input: String = self.tips.iter().map(|o| format!("{o}\n")).collect();
        let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()));
        let out = child.wait_with_output()?;
        writer.join().expect("stdin writer").ok();
        if !out.status.success() {
            return Err(Error::Command {
                args: args.join(" "),
                status: out.status.to_string(),
                stderr: String::from_utf8_lossy(&out.stderr).trim().to_owned(),
            });
        }
        Ok(String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|l| l.parse().ok())
            .collect())
    }
}

/// Parsed commit search, e.g. `author:ann message:"fix race" after:2024-01-01 @me`.
#[derive(Debug, Default, PartialEq)]
struct Query {
    authors: Vec<String>,
    messages: Vec<String>,
    commits: Vec<String>,
    words: Vec<String>,
    file: Option<String>,
    change: Option<String>,
    before: Option<i64>,
    after: Option<i64>,
    me: bool,
}

impl Query {
    fn parse(input: &str) -> Self {
        let mut q = Self::default();
        for token in tokenize(input) {
            let (key, value) = match token.split_once(':') {
                Some((k, v)) if !v.is_empty() => (k.to_lowercase(), v.to_owned()),
                _ => (String::new(), token.clone()),
            };
            let lower = value.to_lowercase();
            match key.as_str() {
                "author" => q.authors.push(lower),
                "message" | "msg" => q.messages.push(lower),
                "commit" | "sha" => q.commits.push(lower),
                "file" => q.file = Some(value),
                "change" => q.change = Some(value),
                "before" => q.before = parse_date(&value),
                "after" => q.after = parse_date(&value),
                _ if token == "@me" => q.me = true,
                _ => q.words.push(token.to_lowercase()),
            }
        }
        q
    }

    fn needs_commit(&self) -> bool {
        !(self.authors.is_empty()
            && self.messages.is_empty()
            && self.commits.is_empty()
            && self.words.is_empty()
            && self.before.is_none()
            && self.after.is_none()
            && !self.me)
    }
}

/// Splits on whitespace, keeping `"quoted strings"` (also after `key:`) together.
fn tokenize(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for ch in input.chars() {
        match ch {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// `YYYY-MM-DD` (UTC midnight) to Unix seconds.
fn parse_date(s: &str) -> Option<i64> {
    let mut parts = s.splitn(3, '-').map(|p| p.parse::<i64>().ok());
    let (y, m, d) = (parts.next()??, parts.next()??, parts.next()??);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    // Days from civil, after Howard Hinnant.
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some((era * 146_097 + doe - 719_468) * 86_400)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_queries() {
        let q =
            Query::parse(r#"author:Ann message:"fix race" file:src/a.rs fix @me after:2024-01-02"#);
        assert_eq!(q.authors, ["ann"]);
        assert_eq!(q.messages, ["fix race"]);
        assert_eq!(q.file.as_deref(), Some("src/a.rs"));
        assert_eq!(q.words, ["fix"]);
        assert!(q.me);
        assert_eq!(q.after, Some(1_704_153_600));
        assert!(!Query::parse("file:x").needs_commit());
    }

    #[test]
    fn parses_dates() {
        assert_eq!(parse_date("1970-01-01"), Some(0));
        assert_eq!(parse_date("2000-03-01"), Some(951_868_800));
        assert_eq!(parse_date("2000-13-01"), None);
        assert_eq!(parse_date("soon"), None);
    }
}
