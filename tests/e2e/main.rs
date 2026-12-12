//! Runs the cewl-rs binary against the fixture site in tests/fixtures/site,
//! served on 127.0.0.1, and compares the output with tests/e2e/expected.

mod compare;
mod server;

use std::path::{Path, PathBuf};
use std::process::Command;

fn expected(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/e2e/expected")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn run(args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_cewl-rs"))
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("e2e");
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(name)
}

#[test]
fn default_wordlist() {
    let site = server::start();
    assert_eq!(run(&[&site.url]), expected("default.txt"));
}

#[test]
fn counts() {
    let site = server::start();
    assert_eq!(run(&["-c", &site.url]), expected("counts.txt"));
}

#[test]
fn lowercase_counts() {
    let site = server::start();
    assert_eq!(
        run(&["-c", "--lowercase", &site.url]),
        expected("lowercase.txt")
    );
}

#[test]
fn length_and_numbers() {
    let site = server::start();
    let out = run(&["-m", "5", "-x", "7", "--with-numbers", &site.url]);
    assert_eq!(out, expected("length-numbers.txt"));
}

#[test]
fn depth_one() {
    let site = server::start();
    assert_eq!(run(&["-d", "1", &site.url]), expected("depth1.txt"));
}

#[test]
fn ignore_robots_and_attrs() {
    let site = server::start();
    let out = run(&[
        "-d",
        "3",
        "--ignore-robots",
        "--attrs",
        "--lowercase",
        &site.url,
    ]);
    assert_eq!(out, expected("all.txt"));
}

#[test]
fn emails_to_file() {
    let site = server::start();
    let words = scratch(&format!("words-{}.txt", site.port));
    let emails = scratch(&format!("emails-{}.txt", site.port));
    let out = run(&[
        "-e",
        "--email-file",
        emails.to_str().unwrap(),
        "-o",
        words.to_str().unwrap(),
        &site.url,
    ]);
    assert!(out.is_empty());
    assert_eq!(
        std::fs::read_to_string(&words).unwrap(),
        expected("default.txt")
    );
    assert_eq!(
        std::fs::read_to_string(&emails).unwrap(),
        expected("emails.txt")
    );
}

#[test]
fn emails_on_stdout() {
    let site = server::start();
    let out = run(&["-e", "-d", "1", &site.url]);
    let (words, emails) = out.split_once("\nEmail addresses found:\n").unwrap();
    assert_eq!(format!("{words}"), expected("depth1.txt"));
    assert_eq!(emails, expected("emails.txt"));
}

#[test]
fn json() {
    let site = server::start();
    let out = run(&["--json", "-e", "-d", "1", &site.url]);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["pages"], 4);
    let words: Vec<&str> = v["words"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w["word"].as_str().unwrap())
        .collect();
    let expected_words = expected("depth1.txt");
    assert_eq!(words, expected_words.lines().collect::<Vec<_>>());
    assert_eq!(v["emails"].as_array().unwrap().len(), 3);
}
