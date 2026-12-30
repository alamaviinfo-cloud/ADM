//! Checks the community's list of add-ons before it is published, with ADM's own rules:
//! `cargo run -p prism-core --example check_list -- list.json [the published list.json] [--unblock]`.
//! Packages that the published list doesn't have yet are downloaded and compared. What it blocks has
//! to stay blocked, unless `--unblock` says that lifting it is meant.

use std::process::ExitCode;

#[tokio::main]
async fn main() -> ExitCode {
    let (words, files): (Vec<String>, Vec<String>) =
        std::env::args().skip(1).partition(|a| a.starts_with("--"));
    let unblock = words.iter().any(|w| w == "--unblock");
    let read = |path: &String| std::fs::read(path).map_err(|e| eprintln!("{path}: {e}"));
    let Some(Ok(new)) = files.first().map(read) else {
        eprintln!("check_list list.json [the published list.json]");
        return ExitCode::from(2);
    };
    let old = match files.get(1).map(read).transpose() {
        Ok(old) => old,
        Err(()) => return ExitCode::from(2),
    };
    let wrong = prism_core::addons::list::check(&new, old.as_deref(), unblock).await;
    for w in &wrong {
        println!("{w}");
    }
    if wrong.is_empty() {
        println!("The list is fine.");
        return ExitCode::SUCCESS;
    }
    ExitCode::FAILURE
}
