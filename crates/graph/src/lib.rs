//! Lane layout for a commit graph.
//!
//! Input is a list of commits in an order where every commit precedes its
//! parents (topological order), each with the row indices of its parents.
//! [`layout`] assigns each row a column and records the edges that touch it.
//!
//! Only edges that end or start at a row's node are stored. Lanes that merely
//! pass through a row are reconstructed on demand by [`Layout::passes`],
//! replaying from a checkpoint, so memory stays proportional to the number
//! of commits rather than commits × active lanes.

/// Rows between lane-state checkpoints.
const CHECKPOINT_INTERVAL: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EdgeKind {
    /// From the top of the row at `col` into the node.
    In,
    /// From the node to the bottom of the row at `col`.
    Out,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Edge {
    pub kind: EdgeKind,
    pub col: u16,
    pub color: u8,
}

/// A lane crossing a row without touching its node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pass {
    pub col: u16,
    pub color: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Node {
    pub col: u16,
    pub color: u8,
}

/// Number of distinct lane colors; colors cycle through `0..PALETTE_SIZE`.
pub const PALETTE_SIZE: u8 = 12;

type LaneState = Vec<Option<u8>>;

#[derive(Debug, Default)]
pub struct Layout {
    nodes: Vec<Node>,
    edge_offsets: Vec<u32>,
    edges: Vec<Edge>,
    checkpoints: Vec<LaneState>,
    max_cols: u16,
}

impl Layout {
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Widest the graph gets, in columns.
    pub fn max_cols(&self) -> u16 {
        self.max_cols
    }

    pub fn node(&self, row: usize) -> Node {
        self.nodes[row]
    }

    pub fn edges(&self, row: usize) -> &[Edge] {
        let start = self.edge_offsets[row] as usize;
        let end = self
            .edge_offsets
            .get(row + 1)
            .map_or(self.edges.len(), |&e| e as usize);
        &self.edges[start..end]
    }

    /// Lanes passing through each row in `start..end`, without touching the node.
    pub fn passes(&self, start: usize, end: usize) -> Vec<Vec<Pass>> {
        let end = end.min(self.len());
        if start >= end {
            return Vec::new();
        }
        let cp = start / CHECKPOINT_INTERVAL;
        let mut lanes = self.checkpoints[cp].clone();
        let mut out = Vec::with_capacity(end - start);
        for row in cp * CHECKPOINT_INTERVAL..end {
            let edges = self.edges(row);
            if row >= start {
                let passes = lanes
                    .iter()
                    .enumerate()
                    .filter_map(|(col, color)| {
                        let color = (*color)?;
                        let touched = edges
                            .iter()
                            .any(|e| e.kind == EdgeKind::In && e.col as usize == col);
                        (!touched).then_some(Pass {
                            col: col as u16,
                            color,
                        })
                    })
                    .collect();
                out.push(passes);
            }
            apply_row(&mut lanes, edges);
        }
        out
    }
}

/// Lane state after a row: incoming lanes end, outgoing lanes begin.
fn apply_row(lanes: &mut LaneState, edges: &[Edge]) {
    for e in edges.iter().filter(|e| e.kind == EdgeKind::In) {
        lanes[e.col as usize] = None;
    }
    for e in edges.iter().filter(|e| e.kind == EdgeKind::Out) {
        let col = e.col as usize;
        if col >= lanes.len() {
            lanes.resize(col + 1, None);
        }
        lanes[col] = Some(e.color);
    }
    while lanes.last() == Some(&None) {
        lanes.pop();
    }
}

/// Lays out `parents[row]` (row indices of each commit's parents, first
/// parent first). Parents that are not in the list (e.g. beyond a shallow
/// boundary) are ignored. A parent index that does not come after its child
/// is ignored as well, since the input must be topologically ordered.
pub fn layout(parents: &[impl AsRef<[u32]>]) -> Layout {
    let n = parents.len();
    let mut out = Layout {
        nodes: Vec::with_capacity(n),
        edge_offsets: Vec::with_capacity(n),
        edges: Vec::with_capacity(n * 2),
        checkpoints: Vec::with_capacity(n / CHECKPOINT_INTERVAL + 1),
        max_cols: 0,
    };
    // Each lane: the row it is heading to, and its color.
    let mut lanes: Vec<Option<(u32, u8)>> = Vec::new();
    let mut next_color: u8 = 0;
    let mut new_color = || {
        let c = next_color;
        next_color = (next_color + 1) % PALETTE_SIZE;
        c
    };

    for (row, row_parents) in parents.iter().enumerate() {
        if row % CHECKPOINT_INTERVAL == 0 {
            out.checkpoints
                .push(lanes.iter().map(|l| l.map(|(_, c)| c)).collect());
        }
        out.edge_offsets.push(out.edges.len() as u32);
        let row = row as u32;

        // Every lane heading here ends at this node; the leftmost hosts it.
        let mut node: Option<Node> = None;
        for (col, lane) in lanes.iter_mut().enumerate() {
            if let Some((target, color)) = *lane
                && target == row
            {
                *lane = None;
                node.get_or_insert(Node {
                    col: col as u16,
                    color,
                });
                out.edges.push(Edge {
                    kind: EdgeKind::In,
                    col: col as u16,
                    color,
                });
            }
        }
        let node = node.unwrap_or_else(|| Node {
            col: free_lane(&mut lanes) as u16,
            color: new_color(),
        });
        out.nodes.push(node);

        let valid = row_parents
            .as_ref()
            .iter()
            .copied()
            .filter(|&p| p > row && (p as usize) < n);
        for (i, parent) in valid.enumerate() {
            let (col, color) = if i == 0 {
                (node.col as usize, node.color)
            } else if let Some(col) = lanes
                .iter()
                .position(|l| matches!(l, Some((t, _)) if *t == parent))
            {
                // Join the lane already heading to this parent.
                out.edges.push(Edge {
                    kind: EdgeKind::Out,
                    col: col as u16,
                    color: lanes[col].unwrap().1,
                });
                continue;
            } else {
                (free_lane(&mut lanes), new_color())
            };
            lanes[col] = Some((parent, color));
            out.edges.push(Edge {
                kind: EdgeKind::Out,
                col: col as u16,
                color,
            });
        }

        while lanes.last() == Some(&None) {
            lanes.pop();
        }
        out.max_cols = out.max_cols.max(lanes.len() as u16).max(node.col + 1);
    }
    out
}

/// Leftmost free lane, growing the lane list when all are taken.
fn free_lane(lanes: &mut Vec<Option<(u32, u8)>>) -> usize {
    match lanes.iter().position(Option::is_none) {
        Some(col) => col,
        None => {
            lanes.push(None);
            lanes.len() - 1
        }
    }
}
