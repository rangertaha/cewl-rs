//! Runs the cewl-rs binary against the fixture site in tests/fixtures/site,
//! served on 127.0.0.1, and compares the output with tests/e2e/expected.

mod compare;
mod server;

use std::path::{Path, PathBuf};
use std::process::Command;

/// Proxy environment variables, which reqwest (and cewl) would honour.
/// Removed from every command so requests only go to the local fixture server.
const PROXY_VARS: &[&str] = &[
    "HTTP_PROXY",
    "http_proxy",
    "HTTPS_PROXY",
    "https_proxy",
    "ALL_PROXY",
    "all_proxy",
    "NO_PROXY",
    "no_proxy",
];

fn without_proxy(mut cmd: Command) -> Command {
    for v in PROXY_VARS {
        cmd.env_remove(v);
    }
    cmd
}

fn command() -> Command {
    without_proxy(Command::new(env!("CARGO_BIN_EXE_cewl-rs")))
}

fn expected(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/e2e/expected")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn run(args: &[&str]) -> String {
    let out = command().args(args).output().unwrap();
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
        "-w",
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

fn run_full(args: &[&str]) -> std::process::Output {
    command().args(args).output().unwrap()
}

#[test]
fn emails_on_stdout_with_output_file() {
    // the README example: words go to the file, emails to stdout without a heading
    let site = server::start();
    let words = scratch(&format!("words-only-{}.txt", site.port));
    let out = run(&["-e", "-w", words.to_str().unwrap(), &site.url]);
    assert_eq!(out, expected("emails.txt"));
    assert_eq!(
        std::fs::read_to_string(&words).unwrap(),
        expected("default.txt")
    );
}

/// The -v lines the README shows, in a stable order.
fn verbose_lines(u: &str) -> Vec<String> {
    let mut want = vec![
        format!("fetching {u} (depth 0)"),
        "skipped http://example.invalid/partner.html: offsite link".to_string(),
        format!("fetching {u}about.html (depth 1)"),
        format!("fetching {u}blog/index.html (depth 1)"),
        format!("fetching {u}contact.html (depth 1)"),
        format!("robots.txt disallows {u}private/secret.html"),
        format!("fetching {u}blog/first-crop.html (depth 2)"),
        format!("fetching {u}index.html (depth 2)"),
        format!("skipped {u}index.html: same content as an earlier page"),
    ];
    want.sort_unstable();
    want
}

#[test]
fn verbose_progress_matches_readme() {
    // the README example: -v goes to stdout like CeWL's, the words to -w
    let site = server::start();
    let words = scratch(&format!("verbose-{}.txt", site.port));
    let out = run_full(&["-v", "-d", "2", "-w", words.to_str().unwrap(), &site.url]);
    assert!(out.status.success());
    assert!(
        out.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        std::fs::read_to_string(&words).unwrap(),
        expected("default.txt")
    );
    let stdout = String::from_utf8(out.stdout).unwrap();
    let mut lines: Vec<&str> = stdout.lines().collect();
    // the summary comes last; the order of the rest depends on timing
    assert_eq!(lines.pop(), Some("5 pages, 65 unique words, 3 emails"));
    lines.sort_unstable();
    assert_eq!(lines, verbose_lines(&site.url));
}

#[test]
fn verbose_progress_comes_before_the_words() {
    let site = server::start();
    let out = run(&["-v", "-d", "2", &site.url]);
    // all progress first, then the summary, then the unchanged wordlist
    let (progress, words) = out
        .split_once("5 pages, 65 unique words, 3 emails\n")
        .unwrap();
    assert_eq!(words, expected("default.txt"));
    let mut lines: Vec<&str> = progress.lines().collect();
    lines.sort_unstable();
    assert_eq!(lines, verbose_lines(&site.url));

    // with --json, stdout stays JSON and progress goes to stderr
    let out = run_full(&["-v", "--json", "-d", "2", &site.url]);
    assert!(out.status.success());
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["pages"], 5);
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(stderr.contains(&format!("fetching {} (depth 0)", site.url)));
    assert!(stderr.ends_with("5 pages, 65 unique words, 3 emails\n"));
}

#[test]
fn password_in_the_start_url_is_never_printed() {
    let site = server::start();
    let url = format!("http://bob:hunter2@127.0.0.1:{}/", site.port);
    let masked = format!("http://bob:***@127.0.0.1:{}/", site.port);
    for args in [
        vec!["-v", "-d", "1", url.as_str()],
        vec!["-v", "--json", "-d", "1", url.as_str()],
    ] {
        let out = run_full(&args);
        assert!(out.status.success());
        let all = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(!all.contains("hunter2"), "{all}");
        assert!(
            all.contains(&format!("fetching {masked} (depth 0)")),
            "{all}"
        );
        assert!(
            all.contains(&format!("fetching {masked}about.html")),
            "{all}"
        );
    }

    // errors on stderr, without -v
    let missing = format!("{url}missing.html");
    let refused = "http://bob:hunter2@127.0.0.1:9/";
    for args in [
        vec!["--ignore-robots", missing.as_str()],
        vec![refused],
        vec!["--allowed", "^/x", url.as_str()],
    ] {
        let out = run_full(&args);
        assert!(!out.status.success());
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!stderr.contains("hunter2"), "{stderr}");
        assert!(stderr.contains("bob:***@127.0.0.1"), "{stderr}");
    }
}

#[test]
fn verbose_group_summary_goes_to_stdout() {
    let site = server::start();
    let words = scratch(&format!("verbose-groups-{}.txt", site.port));
    let out = run_full(&["-v", "-g", "2", "-w", words.to_str().unwrap(), &site.url]);
    assert!(out.status.success());
    assert!(out.stderr.is_empty());
    let stdout = String::from_utf8(out.stdout).unwrap();
    let last = stdout.lines().last().unwrap();
    assert!(last.ends_with(" unique word groups"), "{stdout}");
}

#[test]
fn no_words() {
    let site = server::start();
    // -n alone prints nothing and succeeds
    assert_eq!(run(&["-n", &site.url]), "");
    assert_eq!(run(&["--no-words", "-c", &site.url]), "");
    // as in CeWL, the -g groups are left out too
    assert_eq!(run(&["-n", "-g", "2", &site.url]), "");
    // with -e only the emails are printed, without a heading
    assert_eq!(run(&["-n", "-e", &site.url]), expected("emails.txt"));
    // the -w file is emptied, like CeWL does
    let words = scratch(&format!("no-words-{}.txt", site.port));
    std::fs::write(&words, "old\n").unwrap();
    assert_eq!(run(&["-n", "-w", words.to_str().unwrap(), &site.url]), "");
    assert_eq!(std::fs::read_to_string(&words).unwrap(), "");
    // JSON keeps its shape with an empty word list
    let out = run(&["-n", "--json", "-e", &site.url]);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["pages"], 5);
    assert_eq!(v["words"], serde_json::json!([]));
    assert_eq!(v["emails"].as_array().unwrap().len(), 3);
    let out = run(&["-n", "--json", "-g", "2", &site.url]);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["groups"], serde_json::json!([]));
}

#[test]
fn unsupported_cewl_options_are_named() {
    // never contacted: the options are rejected before any request
    let url = "http://127.0.0.1:9/";
    for (args, name) in [
        (&["--keep-js", url][..], "--keep-js"),
        (&["-v", "--keep-css", url], "--keep-css"),
        (&["--capture-paths", url], "--capture-paths"),
        (&["--capture-subdomains", url], "--capture-subdomains"),
        (&["--capture-domain", url], "--capture-domain"),
        (&["--capture-url-structure", url], "--capture-url-structure"),
    ] {
        let out = run_full(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stdout.is_empty(), "{args:?}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains(name), "{args:?}: {stderr}");
        assert!(stderr.contains("not supported"), "{args:?}: {stderr}");
    }
    // -k/--keep and --meta-temp-dir are accepted and do nothing
    let site = server::start();
    assert_eq!(run(&["-k", &site.url]), expected("default.txt"));
    assert_eq!(run(&["--keep", &site.url]), expected("default.txt"));
    let dir = scratch("meta-temp");
    let dir = dir.to_str().unwrap();
    assert_eq!(
        run(&["--meta-temp-dir", dir, &site.url]),
        expected("default.txt")
    );
}

#[test]
fn completions_and_man_page() {
    for shell in ["bash", "zsh", "fish"] {
        let out = run(&["--completions", shell]);
        assert!(out.contains("cewl-rs"), "{shell}");
        assert!(out.contains("ignore-robots"), "{shell}");
    }
    let man = run(&["--man"]);
    assert!(man.contains(".TH cewl-rs 1"), "{man}");
    assert!(man.contains("Exit status"));
    // --man and --completions don't take a URL
    let out = run_full(&["--man", "http://127.0.0.1:1/"]);
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn unwritable_output_file_is_an_error() {
    let site = server::start();
    let missing = scratch("no-such-dir").join("words.txt");
    for flag in ["-w", "--email-file"] {
        let out = run_full(&[flag, missing.to_str().unwrap(), "-d", "0", &site.url]);
        assert_eq!(out.status.code(), Some(1), "{flag}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("can't create"), "{flag}: {stderr}");
    }
}

/// Runs the binary with stdout going to /dev/full, where every write fails.
#[cfg(target_os = "linux")]
fn run_into_full_disk(args: &[&str]) -> std::process::Output {
    let full = std::fs::OpenOptions::new()
        .write(true)
        .open("/dev/full")
        .unwrap();
    command().args(args).stdout(full).output().unwrap()
}

#[test]
#[cfg(target_os = "linux")]
fn full_disk_is_an_error() {
    let site = server::start();
    let words = scratch(&format!("full-{}.txt", site.port));
    let words = words.to_str().unwrap();
    let url = site.url.as_str();
    for args in [
        &[url][..],
        &["--json", "-e", url],
        &["-c", "-e", url],
        // the words fit in the file, the emails then fail on stdout
        &["-e", "-w", words, url],
        &["--email-file", "/dev/full", "-w", words, url],
        &["-w", "/dev/full", url],
    ] {
        let out = run_into_full_disk(args);
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("No space left on device"),
            "{args:?}: {stderr}"
        );
    }
}
