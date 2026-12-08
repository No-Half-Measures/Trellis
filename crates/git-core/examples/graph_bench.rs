//! Times the graph pipeline on a real repository:
//! `cargo run --release -p git-core --example graph_bench -- <repo>`.

use std::time::Instant;

use git_core::{Git, GraphOptions, Session};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args().nth(1).ok_or("usage: graph_bench <repo>")?;
    let git = Git::discover()?;

    let t = Instant::now();
    let (session, _) = Session::open(git, path.as_ref())?;
    println!("open:            {:>8.1?}", t.elapsed());

    let t = Instant::now();
    let summary = session.load_graph(&GraphOptions::default())?;
    println!(
        "walk + layout:   {:>8.1?}  ({} rows, {} max lanes)",
        t.elapsed(),
        summary.total_rows,
        summary.max_cols
    );

    let t = Instant::now();
    session.graph_rows(0, 200)?;
    println!("first page:      {:>8.1?}  (200 rows)", t.elapsed());

    let mid = summary.total_rows / 2;
    let t = Instant::now();
    session.graph_rows(mid, 200)?;
    println!("middle page:     {:>8.1?}", t.elapsed());

    let t = Instant::now();
    let hits = session.search("message:fix")?;
    println!(
        "search message:  {:>8.1?}  ({} hits, capped)",
        t.elapsed(),
        hits.len()
    );
    Ok(())
}
