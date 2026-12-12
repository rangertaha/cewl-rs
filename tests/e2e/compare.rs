//! Side by side with the original cewl. Opt-in: `cargo test --test e2e -- --ignored`.
//! Skipped when cewl is not installed. Black-box only: both tools crawl the
//! same local fixture site and the word sets are compared.

use std::collections::BTreeSet;
use std::process::Command;

use crate::{run, server, without_proxy};

fn cewl_installed() -> bool {
    Command::new("cewl").arg("--help").output().is_ok()
}

fn word_set(output: &str) -> BTreeSet<String> {
    output
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with("CeWL "))
        .map(|l| l.rsplit_once(", ").map_or(l, |(w, _)| w).to_string())
        .collect()
}

#[test]
#[ignore]
fn same_words_as_cewl() {
    if !cewl_installed() {
        eprintln!("cewl not installed, skipping");
        return;
    }
    let site = server::start();
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("cewl");
    std::fs::create_dir_all(&dir).unwrap();
    let out = without_proxy(Command::new("cewl"))
        .args(["-d", "2", "-m", "3", &site.url])
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(out.status.success());
    let cewl = word_set(&String::from_utf8_lossy(&out.stdout));
    let ours = word_set(&run(&[
        "-d",
        "2",
        "-m",
        "3",
        "--ignore-robots",
        "--attrs",
        &site.url,
    ]));

    let only_cewl: Vec<_> = cewl.difference(&ours).collect();
    let only_ours: Vec<_> = ours.difference(&cewl).collect();
    eprintln!("cewl {} words, cewl-rs {} words", cewl.len(), ours.len());
    eprintln!("only in cewl: {only_cewl:?}");
    eprintln!("only in cewl-rs: {only_ours:?}");

    // Known differences, see the README:
    // cewl reads HTML comments and keeps the letters of words with digits.
    let expected_only_cewl = ["Probat", "address", "archive", "old"];
    assert_eq!(only_cewl, expected_only_cewl.iter().collect::<Vec<_>>());
    assert!(only_ours.is_empty(), "{only_ours:?}");
}
