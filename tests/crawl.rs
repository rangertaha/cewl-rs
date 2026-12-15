//! Crawls fixture pages served by a local axum server on 127.0.0.1.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::{Request, State};
use axum::http::{StatusCode, header};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::get;
use cewl_rs::crawl::{Auth, AuthType, Config, CrawlResult};
use url::Url;

/// Proxy environment variables, which reqwest honours. Removed from the
/// commands run here, and ignored by [`crawl`], so nothing leaves 127.0.0.x.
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

async fn crawl(cfg: &Config) -> anyhow::Result<CrawlResult> {
    let mut cfg = cfg.clone();
    cfg.env_proxy = false;
    cewl_rs::crawl::crawl(&cfg).await
}

fn command() -> std::process::Command {
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_cewl-rs"));
    for v in PROXY_VARS {
        cmd.env_remove(v);
    }
    cmd
}

struct Hit {
    path: String,
    user_agent: String,
    x_test: Option<String>,
}

#[derive(Clone)]
struct Fixture {
    port: u16,
    log: Arc<Mutex<Vec<Hit>>>,
}

async fn record(State(f): State<Fixture>, req: Request) -> Response {
    let ua = req
        .headers()
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_string();
    let extra = req
        .headers()
        .get("x-test")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let path = req.uri().path().to_string();
    f.log.lock().unwrap().push(Hit {
        path: path.clone(),
        user_agent: ua,
        x_test: extra,
    });
    page(&f, &path)
}

fn page(f: &Fixture, path: &str) -> Response {
    let port = f.port;
    match path {
        "/robots.txt" => "User-agent: *\nDisallow: /private/\n".into_response(),
        "/" => Html(format!(
            r#"<!doctype html><html><head><title>Fixture Home</title>
            <meta name="description" content="Metadescription words">
            <style>.hidden {{ color: stylecolor; }}</style>
            <script>var secretscript = "scriptword";</script></head>
            <body><h1>Welcome to the wordlist fixture</h1>
            <p>Welcome again, crawler testing crawler testing crawler.</p>
            <img src="/cat.png" alt="Kitten picture">
            <a href="/about">About us</a>
            <a href="/private/hidden">Hidden</a>
            <a href="/level1">Level one</a>
            <a href="/notes.txt">Notes</a>
            <a href="/moved">Moved</a>
            <a href="/missing">Missing</a>
            <a href="http://localhost:{port}/offsite">Elsewhere</a>
            <a href="mailto:Owner@Example.test">Mail</a>
            <a href="/to-private"></a><a href="/to-offsite"></a><a href="/"></a>
            <a href="/%70rivate/hidden"></a>
            </body></html>"#
        ))
        .into_response(),
        "/about" => Html(
            "<p>About page. Contact team@example.test for café naïve résumé info.</p>
             <p>Room 101 opened in 2024.</p>",
        )
        .into_response(),
        "/level1" => Html(r#"<p>levelonetext</p><a href="/level2">next</a>"#).into_response(),
        "/level2" => Html(r#"<p>leveltwotext</p><a href="/level3">next</a>"#).into_response(),
        "/level3" => Html("<p>levelthreetext</p>").into_response(),
        "/private/hidden" => Html("<p>hiddenword</p>").into_response(),
        "/offsite" => Html("<p>offsiteword</p>").into_response(),
        "/moved" => Redirect::temporary("/redirected").into_response(),
        "/redirected" => Html("<p>redirectedword</p>").into_response(),
        "/to-private" => Redirect::temporary("/private/hidden").into_response(),
        "/to-offsite" => {
            Redirect::temporary(&format!("http://localhost:{port}/offsite")).into_response()
        }
        "/loop" => Redirect::temporary("/loop").into_response(),
        "/no-location" => StatusCode::FOUND.into_response(),
        _ if path.starts_with("/chain/") => {
            let n: u32 = path["/chain/".len()..].parse().unwrap_or(0);
            Redirect::temporary(&format!("/chain/{}", n + 1)).into_response()
        }
        "/latin1-meta" => (
            [(header::CONTENT_TYPE, "text/html")],
            b"<html><head><meta charset=\"iso-8859-1\"></head><p>gar\xe7on cr\xe8me</p>".to_vec(),
        )
            .into_response(),
        "/latin1-http-equiv" => (
            [(header::CONTENT_TYPE, "text/html")],
            b"<meta http-equiv=Content-Type content='text/html; charset=windows-1252'><p>na\xefve</p>"
                .to_vec(),
        )
            .into_response(),
        "/latin1-header" => (
            [(header::CONTENT_TYPE, "text/html; charset=ISO-8859-1")],
            b"<meta charset=utf-8><p>fa\xe7ade</p>".to_vec(),
        )
            .into_response(),
        "/notes.txt" => ([(header::CONTENT_TYPE, "text/plain")], "plaintextword").into_response(),
        "/gone.txt" => (
            StatusCode::NOT_FOUND,
            [(header::CONTENT_TYPE, "text/plain")],
            "gonetextword",
        )
            .into_response(),
        "/login" => (StatusCode::UNAUTHORIZED, Html("<p>loginword</p>")).into_response(),
        "/broken" => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Html(r#"<p>servererrorword</p><a href="/behind-error">x</a>"#),
        )
            .into_response(),
        "/behind-error" => Html("<p>behinderrorword</p>").into_response(),
        _ => (StatusCode::NOT_FOUND, Html("<p>notfoundword</p>")).into_response(),
    }
}

async fn start_server() -> Fixture {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let fixture = Fixture {
        port: listener.local_addr().unwrap().port(),
        log: Arc::default(),
    };
    let app = Router::new()
        .fallback(get(record))
        .with_state(fixture.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    fixture
}

fn config(f: &Fixture) -> Config {
    Config::new(Url::parse(&format!("http://127.0.0.1:{}/", f.port)).unwrap())
}

fn has(r: &CrawlResult, w: &str) -> bool {
    r.words.contains_key(w)
}

fn paths(f: &Fixture) -> Vec<String> {
    f.log
        .lock()
        .unwrap()
        .iter()
        .map(|h| h.path.clone())
        .collect()
}

#[tokio::test]
async fn default_crawl() {
    let f = start_server().await;
    let r = crawl(&config(&f)).await.unwrap();

    assert!(has(&r, "Welcome") && has(&r, "Fixture") && has(&r, "About"));
    assert_eq!(r.words["crawler"], 3);
    assert_eq!(r.words["Welcome"], 2);
    assert!(has(&r, "levelonetext") && has(&r, "leveltwotext"));
    assert!(
        !has(&r, "levelthreetext"),
        "depth 2 should stop before level3"
    );
    assert!(has(&r, "redirectedword"));
    assert!(has(&r, "café") && has(&r, "naïve") && has(&r, "résumé"));
    // the text of an HTML 404 page is kept, as in CeWL
    assert!(has(&r, "notfoundword"));

    for w in [
        "scriptword",
        "secretscript",
        "stylecolor",
        "hiddenword",
        "offsiteword",
        "plaintextword",
        "Kitten",
        "Metadescription",
        "101",
        "2024",
    ] {
        assert!(!has(&r, w), "unexpected word {w}");
    }

    let p = paths(&f);
    assert_eq!(p[0], "/robots.txt");
    assert_eq!(p.iter().filter(|x| *x == "/robots.txt").count(), 1);
    assert!(!p.contains(&"/private/hidden".to_string()));
    // the same path with an escaped letter is disallowed too
    assert!(!p.contains(&"/%70rivate/hidden".to_string()), "{p:?}");
}

#[tokio::test]
async fn error_pages_are_read_like_cewl() {
    let f = start_server().await;
    let mut cfg = config(&f);
    cfg.depth = 1;
    // a 500 page's words and links are used, as in CeWL
    cfg.start = Url::parse(&format!("http://127.0.0.1:{}/broken", f.port)).unwrap();
    let r = crawl(&cfg).await.unwrap();
    assert!(has(&r, "servererrorword") && has(&r, "behinderrorword"));
    assert_eq!(r.pages.len(), 2);

    // but not a 401 or an error that isn't HTML
    for path in ["/login", "/gone.txt"] {
        cfg.start = Url::parse(&format!("http://127.0.0.1:{}{path}", f.port)).unwrap();
        let r = crawl(&cfg).await.unwrap();
        assert!(r.pages.is_empty(), "{path}");
        assert!(r.words.is_empty(), "{path}");
    }
}

#[tokio::test]
async fn depth_zero_fetches_only_start_page() {
    let f = start_server().await;
    let mut cfg = config(&f);
    cfg.depth = 0;
    let r = crawl(&cfg).await.unwrap();
    assert_eq!(r.pages.len(), 1);
    assert!(has(&r, "Welcome") && has(&r, "About"));
    assert!(!has(&r, "levelonetext"));
}

#[tokio::test]
async fn deeper_depth() {
    let f = start_server().await;
    let mut cfg = config(&f);
    cfg.depth = 3;
    let r = crawl(&cfg).await.unwrap();
    assert!(has(&r, "levelthreetext"));
}

#[tokio::test]
async fn exclude_paths() {
    let f = start_server().await;
    let mut cfg = config(&f);
    cfg.exclude = ["/about".to_string(), "/moved".to_string()].into();
    let r = crawl(&cfg).await.unwrap();
    assert!(has(&r, "levelonetext"));
    assert!(!has(&r, "résumé") && !has(&r, "redirectedword"));
    let p = paths(&f);
    assert!(!p.contains(&"/about".to_string()) && !p.contains(&"/moved".to_string()));
}

#[tokio::test]
async fn allowed_paths() {
    let f = start_server().await;
    let mut cfg = config(&f);
    cfg.depth = 3;
    // the start page has to match too, as in CeWL
    cfg.allowed = Some(regex::Regex::new("^/$|^/(level|moved)").unwrap());
    let r = crawl(&cfg).await.unwrap();
    assert!(has(&r, "Welcome") && has(&r, "levelthreetext"));
    assert!(!has(&r, "résumé"));
    // /moved is followed, but where it redirects to doesn't match
    assert!(!has(&r, "redirectedword"));
    let p = paths(&f);
    assert!(p.contains(&"/moved".to_string()), "{p:?}");
    assert!(!p.contains(&"/about".to_string()) && !p.contains(&"/redirected".to_string()));
}

#[tokio::test]
async fn exclude_needs_the_exact_path() {
    let f = start_server().await;
    let mut cfg = config(&f);
    // "/level" doesn't exclude "/level1"; a redirect target is checked too
    cfg.exclude = ["/level".to_string(), "/redirected".to_string()].into();
    let r = crawl(&cfg).await.unwrap();
    assert!(has(&r, "levelonetext") && !has(&r, "redirectedword"));
    let p = paths(&f);
    assert!(p.contains(&"/moved".to_string()), "{p:?}");
    assert!(!p.contains(&"/redirected".to_string()), "{p:?}");
}

#[tokio::test]
async fn path_filters_apply_to_the_start_url() {
    // as in CeWL, whose URL checks also see the start URL
    let f = start_server().await;
    let mut cfg = config(&f);
    cfg.allowed = Some(regex::Regex::new("^/level").unwrap());
    assert!(crawl(&cfg).await.unwrap().pages.is_empty());
    // the host isn't part of what --allowed is matched against
    cfg.allowed = Some(regex::Regex::new("127").unwrap());
    assert!(crawl(&cfg).await.unwrap().pages.is_empty());
    cfg.allowed = None;
    cfg.exclude = ["/".to_string()].into();
    assert!(crawl(&cfg).await.unwrap().pages.is_empty());
    // nothing was requested, not even robots.txt
    assert!(paths(&f).is_empty(), "{:?}", paths(&f));
}

#[tokio::test]
async fn path_filters_apply_when_the_start_url_redirects() {
    let f = start_server().await;
    let start = Url::parse(&format!("http://127.0.0.1:{}/moved", f.port)).unwrap();
    let mut cfg = Config::new(start);
    cfg.exclude = ["/redirected".to_string()].into();
    assert!(crawl(&cfg).await.unwrap().pages.is_empty());
    cfg.exclude.clear();
    cfg.allowed = Some(regex::Regex::new("^/moved").unwrap());
    assert!(crawl(&cfg).await.unwrap().pages.is_empty());
    let p = paths(&f);
    assert!(p.contains(&"/moved".to_string()), "{p:?}");
    assert!(!p.contains(&"/redirected".to_string()), "{p:?}");
}

#[tokio::test]
async fn ignore_robots() {
    let f = start_server().await;
    let mut cfg = config(&f);
    cfg.robots = false;
    let r = crawl(&cfg).await.unwrap();
    assert!(has(&r, "hiddenword"));
    assert!(!paths(&f).contains(&"/robots.txt".to_string()));
}

#[tokio::test]
async fn offsite_links() {
    let f = start_server().await;
    let mut cfg = config(&f);
    cfg.offsite = true;
    let r = crawl(&cfg).await.unwrap();
    assert!(has(&r, "offsiteword"));
}

#[tokio::test]
async fn attrs_and_word_options() {
    let f = start_server().await;
    let mut cfg = config(&f);
    cfg.attrs = true;
    cfg.words.lowercase = true;
    cfg.words.with_numbers = true;
    cfg.words.min_len = 4;
    cfg.words.max_len = Some(8);
    let r = crawl(&cfg).await.unwrap();
    assert!(has(&r, "kitten"));
    // longer than the max length
    assert!(!has(&r, "metadescription"));
    assert!(has(&r, "picture") && has(&r, "words"));
    assert!(has(&r, "2024") && !has(&r, "101"));
    assert_eq!(r.words["welcome"], 2);
    assert!(r.words.keys().all(|w| (4..=8).contains(&w.chars().count())));
    assert!(r.words.keys().all(|w| w.to_lowercase() == *w));
}

#[tokio::test]
async fn emails() {
    let f = start_server().await;
    let r = crawl(&config(&f)).await.unwrap();
    let emails: Vec<_> = r.emails.iter().map(String::as_str).collect();
    assert_eq!(emails, ["owner@example.test", "team@example.test"]);
}

#[tokio::test]
async fn max_pages() {
    let f = start_server().await;
    let mut cfg = config(&f);
    cfg.max_pages = Some(2);
    let r = crawl(&cfg).await.unwrap();
    assert_eq!(r.pages.len(), 2);
    assert_eq!(paths(&f).iter().filter(|p| *p != "/robots.txt").count(), 2);
}

#[tokio::test]
async fn user_agent_and_headers() {
    let f = start_server().await;
    let mut cfg = config(&f);
    cfg.depth = 0;
    cfg.user_agent = "TestAgent/9".into();
    cfg.headers = vec!["X-Test: hello".into()];
    crawl(&cfg).await.unwrap();
    let log = f.log.lock().unwrap();
    assert!(
        log.iter()
            .all(|h| h.user_agent == "TestAgent/9" && h.x_test.as_deref() == Some("hello"))
    );
}

#[tokio::test]
async fn delay_spaces_requests() {
    let f = start_server().await;
    let mut cfg = config(&f);
    cfg.depth = 0;
    cfg.robots = true;
    cfg.delay = Duration::from_millis(300);
    let t = Instant::now();
    crawl(&cfg).await.unwrap();
    // robots.txt plus the start page
    assert!(t.elapsed() >= Duration::from_millis(300));
}

#[tokio::test(flavor = "multi_thread")]
async fn cli_writes_counts_and_emails() {
    let f = start_server().await;
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("cli-{}", f.port));
    std::fs::create_dir_all(&dir).unwrap();
    let words_file = dir.join("words.txt");
    let emails_file = dir.join("emails.txt");
    let url = format!("http://127.0.0.1:{}/", f.port);

    let args = vec![
        url,
        "-d".into(),
        "1".into(),
        "-c".into(),
        "--lowercase".into(),
        "-e".into(),
        "--email-file".into(),
        emails_file.to_string_lossy().into_owned(),
        "-w".into(),
        words_file.to_string_lossy().into_owned(),
    ];
    let out = tokio::task::spawn_blocking(move || command().args(args).output().unwrap())
        .await
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.stdout.is_empty());

    let words = std::fs::read_to_string(&words_file).unwrap();
    let mut lines = words.lines();
    assert_eq!(lines.next(), Some("crawler, 3"));
    assert!(words.lines().any(|l| l == "welcome, 2"));
    let emails = std::fs::read_to_string(&emails_file).unwrap();
    assert_eq!(emails, "owner@example.test\nteam@example.test\n");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test]
async fn word_groups() {
    let f = start_server().await;
    let mut cfg = config(&f);
    cfg.depth = 0;
    let r = crawl(&cfg).await.unwrap();
    assert!(r.groups.is_empty());

    cfg.groups = 2;
    let r = crawl(&cfg).await.unwrap();
    assert_eq!(r.groups["crawler testing"], 2);
    assert_eq!(r.groups["testing crawler"], 2);
    // short words count towards groups even though -m drops them as words
    assert!(r.groups.contains_key("Welcome to") && !has(&r, "to"));
    assert!(r.groups.keys().all(|g| g.split(' ').count() == 2));
}

#[tokio::test(flavor = "multi_thread")]
async fn cli_word_groups() {
    let f = start_server().await;
    let url = format!("http://127.0.0.1:{}/", f.port);
    let out = tokio::task::spawn_blocking(move || {
        run_cli(vec![
            url.clone(),
            "-d".into(),
            "0".into(),
            "-c".into(),
            "-g".into(),
            "2".into(),
        ])
    })
    .await
    .unwrap();
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    // "word, count" lines: the words first, then the groups (which have a space)
    let entries: Vec<&str> = text
        .lines()
        .map(|l| l.rsplit_once(", ").unwrap().0)
        .collect();
    assert_eq!(text.lines().next(), Some("crawler, 3"));
    let first_group = entries.iter().position(|e| e.contains(' ')).unwrap();
    assert!(entries[first_group..].iter().all(|e| e.contains(' ')));
    assert_eq!(text.lines().nth(first_group), Some("crawler testing, 2"));

    let url = format!("http://127.0.0.1:{}/", f.port);
    let out = tokio::task::spawn_blocking(move || {
        run_cli(vec![
            url,
            "-d".into(),
            "0".into(),
            "--json".into(),
            "--groups".into(),
            "3".into(),
        ])
    })
    .await
    .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["groups"][0]["group"], "crawler testing crawler");
    assert_eq!(v["groups"][0]["count"], 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn cli_json() {
    let f = start_server().await;
    let url = format!("http://127.0.0.1:{}/", f.port);
    let out = tokio::task::spawn_blocking(move || {
        command()
            .args([url.as_str(), "-d", "0", "--json"])
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    assert!(out.status.success());
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["pages"], 1);
    assert_eq!(v["words"][0]["word"], "crawler");
    assert_eq!(v["words"][0]["count"], 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn cli_closed_stdout_is_not_an_error() {
    let f = start_server().await;
    let url = format!("http://127.0.0.1:{}/", f.port);
    let out = tokio::task::spawn_blocking(move || {
        let mut child = command()
            .args([url.as_str(), "-d", "0"])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        // like `cewl-rs ... | head -0`: the reader goes away before any output
        drop(child.stdout.take());
        child.wait_with_output().unwrap()
    })
    .await
    .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.stderr.is_empty());
}

#[tokio::test]
async fn redirects_are_checked_like_links() {
    let f = start_server().await;
    let r = crawl(&config(&f)).await.unwrap();
    assert!(has(&r, "redirectedword"));
    assert!(!has(&r, "hiddenword") && !has(&r, "offsiteword"));
    let p = paths(&f);
    assert!(p.contains(&"/to-private".to_string()));
    assert!(p.contains(&"/to-offsite".to_string()));
    // neither robots.txt nor the same host rule may be bypassed by a redirect
    assert!(!p.contains(&"/private/hidden".to_string()), "{p:?}");
    assert!(!p.contains(&"/offsite".to_string()), "{p:?}");
}

#[tokio::test]
async fn redirect_loop_ends() {
    let f = start_server().await;
    let mut cfg = config(&f);
    cfg.start = Url::parse(&format!("http://127.0.0.1:{}/loop", f.port)).unwrap();
    let r = crawl(&cfg).await.unwrap();
    assert!(r.pages.is_empty());
    assert!(paths(&f).iter().filter(|p| *p == "/loop").count() <= 10);
}

#[tokio::test]
async fn start_page_may_redirect_to_another_host() {
    let f = start_server().await;
    let mut cfg = config(&f);
    cfg.depth = 0;
    cfg.start = Url::parse(&format!("http://127.0.0.1:{}/to-offsite", f.port)).unwrap();
    let r = crawl(&cfg).await.unwrap();
    assert!(has(&r, "offsiteword"));
    assert_eq!(r.pages[0].host_str(), Some("localhost"));
}

#[tokio::test]
async fn charset_from_meta_or_header() {
    let f = start_server().await;
    for (path, words) in [
        ("/latin1-meta", &["garçon", "crème"][..]),
        ("/latin1-http-equiv", &["naïve"]),
        // the Content-Type header wins over the meta tag
        ("/latin1-header", &["façade"]),
    ] {
        let mut cfg = config(&f);
        cfg.depth = 0;
        cfg.start = Url::parse(&format!("http://127.0.0.1:{}{path}", f.port)).unwrap();
        let r = crawl(&cfg).await.unwrap();
        for w in words {
            assert!(has(&r, w), "{path}: {:?}", r.words);
        }
    }
}

/// Answers every request with a 200 whose body never ends.
async fn start_endless_server() -> u16 {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut req = [0u8; 4096];
                let n = sock.read(&mut req).await.unwrap_or(0);
                let robots = req[..n].starts_with(b"GET /robots.txt ");
                let (ctype, chunk) = if robots {
                    ("text/plain", "# robots comment line\n".repeat(4096))
                } else {
                    ("text/html", "endless words ".repeat(4096))
                };
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nConnection: close\r\n\r\n"
                );
                if sock.write_all(head.as_bytes()).await.is_err() {
                    return;
                }
                while sock.write_all(chunk.as_bytes()).await.is_ok() {}
            });
        }
    });
    port
}

#[tokio::test]
async fn endless_bodies_are_cut_off() {
    let port = start_endless_server().await;
    let mut cfg = Config::new(Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap());
    cfg.timeout = Duration::from_secs(5);
    // Reading the whole body would hit the timeout and give no pages.
    let r = crawl(&cfg).await.unwrap();
    assert_eq!(r.pages.len(), 1);
    assert!(has(&r, "endless") && has(&r, "words"));
}

#[tokio::test(flavor = "multi_thread")]
async fn cli_warns_when_robots_txt_fails() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    // robots.txt never answers, so the request times out
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut req = [0u8; 4096];
                let n = sock.read(&mut req).await.unwrap_or(0);
                if req[..n].starts_with(b"GET /robots.txt ") {
                    tokio::time::sleep(Duration::from_secs(30)).await;
                    return;
                }
                let _ = sock
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 13\r\nConnection: close\r\n\r\n<p>hello</p>\n")
                    .await;
            });
        }
    });
    let url = format!("http://127.0.0.1:{port}/");
    let out = tokio::task::spawn_blocking(move || {
        command()
            .args([url.as_str(), "-d", "0", "--timeout", "1"])
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("robots.txt"), "{stderr}");
}

#[tokio::test]
async fn start_url_fragment_is_ignored() {
    let f = start_server().await;
    let mut cfg = config(&f);
    cfg.depth = 1;
    cfg.start = Url::parse(&format!("http://127.0.0.1:{}/#top", f.port)).unwrap();
    let r = crawl(&cfg).await.unwrap();
    assert_eq!(paths(&f).iter().filter(|p| *p == "/").count(), 1);
    assert_eq!(r.pages[0].fragment(), None);
}

/// Logs the headers of each request; redirects `/` on 127.0.0.1 to the
/// other address and links to it from `/page`.
async fn start_header_logger(addr: &str, other: Option<String>) -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = tokio::net::TcpListener::bind(format!("{addr}:0"))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let log: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = log.clone();
    let app = Router::new().fallback(get(move |req: Request| {
        let seen = seen.clone();
        let other = other.clone();
        async move {
            let h = req.headers();
            let mut line = req.uri().path().to_string();
            for name in ["authorization", "cookie", "proxy-authorization", "x-test"] {
                if let Some(v) = h.get(name) {
                    line.push_str(&format!(" {name}={}", v.to_str().unwrap()));
                }
            }
            seen.lock().unwrap().push(line);
            match (req.uri().path(), other) {
                ("/robots.txt", _) => "".into_response(),
                ("/", Some(o)) => Redirect::temporary(&format!("{o}/")).into_response(),
                ("/page", Some(o)) => {
                    Html(format!(r#"<p>startword</p><a href="{o}/">x</a>"#)).into_response()
                }
                _ => Html("<p>otherword</p>").into_response(),
            }
        }
    }));
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (port, log)
}

#[tokio::test]
async fn credentials_stay_on_the_start_host() {
    let (other_port, other_log) = start_header_logger("127.0.0.2", None).await;
    let other = format!("http://127.0.0.2:{other_port}");
    let (port, start_log) = start_header_logger("127.0.0.1", Some(other)).await;

    for (path, offsite) in [("/", false), ("/page", true)] {
        let mut cfg = Config::new(Url::parse(&format!("http://127.0.0.1:{port}{path}")).unwrap());
        cfg.offsite = offsite;
        cfg.headers = vec![
            "Authorization: Bearer secret".into(),
            "Cookie: session=secret".into(),
            "Proxy-Authorization: Basic secret".into(),
            "X-Test: everywhere".into(),
        ];
        let r = crawl(&cfg).await.unwrap();
        assert!(has(&r, "otherword"), "{path}");
    }

    let start_log = start_log.lock().unwrap();
    let other_log = other_log.lock().unwrap();
    assert!(
        start_log
            .iter()
            .all(|l| l.contains("authorization=Bearer secret")
                && l.contains("cookie=session=secret")
                // only ever sent to a --proxy
                && !l.contains("proxy-authorization")),
        "{start_log:?}"
    );
    assert!(!other_log.is_empty());
    for line in other_log.iter() {
        assert!(!line.contains("secret"), "{line}");
        assert!(line.contains("x-test=everywhere"), "{line}");
    }
}

#[tokio::test]
async fn another_port_on_the_same_host_is_offsite() {
    // as in CeWL, which compares the scheme, host and port
    let (other_port, other_log) = start_header_logger("127.0.0.1", None).await;
    let other = format!("http://127.0.0.1:{other_port}");
    let (port, _) = start_header_logger("127.0.0.1", Some(other.clone())).await;
    let start = format!("http://127.0.0.1:{port}/page");

    let mut cfg = Config::new(Url::parse(&start).unwrap());
    cfg.headers = vec!["Authorization: Bearer secret".into()];
    let r = crawl(&cfg).await.unwrap();
    assert!(has(&r, "startword") && !has(&r, "otherword"));
    assert!(other_log.lock().unwrap().is_empty());

    // with -o it's followed, without the start host's credentials
    cfg.offsite = true;
    let r = crawl(&cfg).await.unwrap();
    assert!(has(&r, "otherword"));
    let other_log = other_log.lock().unwrap();
    assert!(!other_log.is_empty());
    assert!(
        other_log.iter().all(|l| !l.contains("secret")),
        "{other_log:?}"
    );
}

#[test]
fn another_scheme_on_the_same_host_is_offsite() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let listener = rt
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let app = Router::new().fallback(get(move || async move {
        Html(format!(
            r#"<p>startword</p><a href="https://127.0.0.1:{port}/secure">x</a>"#
        ))
    }));
    rt.spawn(async move { axum::serve(listener, app).await.unwrap() });
    let out = command()
        .args([
            "-v",
            "--ignore-robots",
            &format!("http://127.0.0.1:{port}/"),
        ])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success());
    assert!(
        stdout.contains(&format!(
            "skipped https://127.0.0.1:{port}/secure: offsite link"
        )),
        "{stdout}"
    );
    assert!(
        out.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

const AUTH_NONCE: &str = "7b2f0c9e4d1a";
/// A digest challenge with a lowercase scheme name, which is allowed.
const DIGEST_CHALLENGE: &str =
    "digest realm=\"cewl test\", qop=\"auth\", nonce=\"7b2f0c9e4d1a\", algorithm=MD5";

/// Whether `h` has a valid digest response for admin/s3cret and `path`.
fn digest_ok(h: &axum::http::HeaderMap, path: &str) -> bool {
    let Some(v) = h.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()) else {
        return false;
    };
    let Ok(auth) = digest_auth::AuthorizationHeader::parse(v) else {
        return false;
    };
    if auth.username != "admin" || auth.uri != path || auth.nonce != AUTH_NONCE || auth.nc == 0 {
        return false;
    }
    // work out the response the client should have sent
    let mut prompt = digest_auth::parse(&DIGEST_CHALLENGE[7..]).unwrap();
    prompt.nc = auth.nc - 1;
    let mut ctx = digest_auth::AuthContext::new("admin", "s3cret", path);
    if let Some(c) = &auth.cnonce {
        ctx.set_custom_cnonce(c.clone());
    }
    prompt
        .respond(&ctx)
        .is_ok_and(|want| want.response == auth.response)
}

/// Serves `/` (linking to `/page` and, if given, to `other`) and `/page`,
/// but only with basic or digest auth for admin/s3cret. Logs each request's
/// path, status and Authorization header.
async fn start_auth_server(
    digest: bool,
    other: Option<String>,
) -> (u16, Arc<Mutex<Vec<(String, u16, String)>>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let log: Arc<Mutex<Vec<(String, u16, String)>>> = Arc::default();
    let seen = log.clone();
    let app = Router::new().fallback(get(move |req: Request| {
        let seen = seen.clone();
        let other = other.clone();
        async move {
            let path = req.uri().path().to_string();
            let h = req.headers();
            let sent = h
                .get(header::AUTHORIZATION)
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default()
                .to_string();
            let ok = if digest {
                digest_ok(h, &path)
            } else {
                sent == "Basic YWRtaW46czNjcmV0"
            };
            let resp = if !ok {
                let mut r = StatusCode::UNAUTHORIZED.into_response();
                let headers = r.headers_mut();
                // a basic challenge first, so the client has to pick the digest one
                headers.append(
                    header::WWW_AUTHENTICATE,
                    "Basic realm=\"cewl test\"".parse().unwrap(),
                );
                if digest {
                    headers.append(header::WWW_AUTHENTICATE, DIGEST_CHALLENGE.parse().unwrap());
                }
                r
            } else {
                match (path.as_str(), &other) {
                    ("/robots.txt", _) => "".into_response(),
                    ("/", Some(o)) => Html(format!(
                        r#"<p>startword</p><a href="/page">x</a><a href="{o}/">y</a>"#
                    ))
                    .into_response(),
                    ("/", None) => Html(r#"<p>startword</p><a href="/page">x</a>"#).into_response(),
                    _ => Html("<p>pageword</p>").into_response(),
                }
            };
            seen.lock()
                .unwrap()
                .push((path, resp.status().as_u16(), sent));
            resp
        }
    }));
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (port, log)
}

fn auth_config(port: u16, kind: AuthType, pass: &str) -> Config {
    let mut cfg = Config::new(Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap());
    cfg.auth = Some(Auth {
        kind,
        user: "admin".into(),
        pass: pass.into(),
    });
    cfg
}

#[tokio::test]
async fn basic_auth() {
    let (port, log) = start_auth_server(false, None).await;
    let r = crawl(&auth_config(port, AuthType::Basic, "s3cret"))
        .await
        .unwrap();
    assert!(has(&r, "startword") && has(&r, "pageword"));
    {
        let log = log.lock().unwrap();
        assert!(log.iter().all(|(_, status, _)| *status == 200), "{log:?}");
    }

    // without auth every page is a 401
    let (port, _) = start_auth_server(false, None).await;
    let cfg = Config::new(Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap());
    assert!(crawl(&cfg).await.unwrap().pages.is_empty());
}

#[tokio::test]
async fn digest_auth() {
    let (port, log) = start_auth_server(true, None).await;
    let r = crawl(&auth_config(port, AuthType::Digest, "s3cret"))
        .await
        .unwrap();
    assert!(has(&r, "startword") && has(&r, "pageword"));
    let log = log.lock().unwrap();
    // one 401 for the challenge; later requests reuse it
    let statuses: Vec<u16> = log.iter().map(|(_, s, _)| *s).collect();
    assert_eq!(statuses, [401, 200, 200, 200], "{log:?}");
    assert_eq!(log[0].2, "", "the first request has no credentials");
    // the nonce count goes up with each request
    let nc: Vec<u32> = log[1..]
        .iter()
        .map(|(_, _, a)| digest_auth::AuthorizationHeader::parse(a).unwrap().nc)
        .collect();
    assert_eq!(nc, [1, 2, 3]);
}

#[tokio::test]
async fn digest_auth_with_a_wrong_password_stops() {
    let (port, log) = start_auth_server(true, None).await;
    let r = crawl(&auth_config(port, AuthType::Digest, "wrong"))
        .await
        .unwrap();
    assert!(r.pages.is_empty());
    let log = log.lock().unwrap();
    // robots.txt and / are each tried at most twice
    assert!(log.len() <= 4, "{log:?}");
    assert!(log.iter().all(|(_, s, _)| *s == 401));
}

#[tokio::test]
async fn auth_stays_on_the_start_host() {
    let (other_port, other_log) = start_header_logger("127.0.0.2", None).await;
    let other = format!("http://127.0.0.2:{other_port}");
    for digest in [false, true] {
        let (port, _) = start_auth_server(digest, Some(other.clone())).await;
        let kind = if digest {
            AuthType::Digest
        } else {
            AuthType::Basic
        };
        let mut cfg = auth_config(port, kind, "s3cret");
        cfg.offsite = true;
        let r = crawl(&cfg).await.unwrap();
        assert!(has(&r, "pageword") && has(&r, "otherword"));
    }
    let other_log = other_log.lock().unwrap();
    assert!(!other_log.is_empty());
    assert!(
        other_log.iter().all(|l| !l.contains("authorization")),
        "{other_log:?}"
    );
}

#[tokio::test]
async fn auth_and_an_authorization_header_conflict() {
    let mut cfg = auth_config(9, AuthType::Basic, "s3cret");
    cfg.headers = vec!["Authorization: Bearer x".into()];
    let err = crawl(&cfg).await.unwrap_err();
    assert!(format!("{err:#}").contains("not both"), "{err:#}");
}

#[tokio::test]
async fn robots_txt_redirect_to_another_host_is_followed() {
    // RFC 9309 asks crawlers to follow robots.txt redirects across hosts too.
    let robots_host = tokio::net::TcpListener::bind("127.0.0.2:0").await.unwrap();
    let robots_port = robots_host.local_addr().unwrap().port();
    let app = Router::new().fallback(get(|req: Request| async move {
        match req.uri().path() {
            "/robots.txt" => "User-agent: *\nDisallow: /private\n".into_response(),
            _ => StatusCode::NOT_FOUND.into_response(),
        }
    }));
    tokio::spawn(async move { axum::serve(robots_host, app).await.unwrap() });

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let log: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = log.clone();
    let app = Router::new().fallback(get(move |req: Request| {
        let seen = seen.clone();
        async move {
            let path = req.uri().path().to_string();
            seen.lock().unwrap().push(path.clone());
            match path.as_str() {
                "/robots.txt" => {
                    Redirect::permanent(&format!("http://127.0.0.2:{robots_port}/robots.txt"))
                        .into_response()
                }
                "/" => Html(r#"<p>homeword</p><a href="/private/x">x</a>"#).into_response(),
                _ => Html("<p>privateword</p>").into_response(),
            }
        }
    }));
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let cfg = Config::new(Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap());
    let r = crawl(&cfg).await.unwrap();
    assert!(has(&r, "homeword"));
    assert!(!has(&r, "privateword"));
    assert!(!log.lock().unwrap().contains(&"/private/x".to_string()));
}

fn run_cli(args: Vec<String>) -> std::process::Output {
    command().args(args).output().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn cli_email_file_is_written_without_e_and_with_json() {
    let f = start_server().await;
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("email-{}", f.port));
    std::fs::create_dir_all(&dir).unwrap();
    let url = format!("http://127.0.0.1:{}/", f.port);

    // --email-file on its own
    let file = dir.join("plain.txt");
    let args = vec![
        url.clone(),
        "-d".into(),
        "0".into(),
        "--email-file".into(),
        file.to_string_lossy().into_owned(),
    ];
    let out = tokio::task::spawn_blocking(move || run_cli(args))
        .await
        .unwrap();
    assert!(out.status.success());
    assert!(!String::from_utf8_lossy(&out.stdout).contains("owner@example.test"));
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "owner@example.test\n"
    );

    // with --json the emails go to the file, not into the JSON
    let file = dir.join("json.txt");
    let args = vec![
        url,
        "-d".into(),
        "0".into(),
        "--json".into(),
        "-e".into(),
        "--email-file".into(),
        file.to_string_lossy().into_owned(),
    ];
    let out = tokio::task::spawn_blocking(move || run_cli(args))
        .await
        .unwrap();
    assert!(out.status.success());
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(v.get("emails").is_none(), "{v}");
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "owner@example.test\n"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn cli_errors_show_their_cause() {
    // a port nothing listens on
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let url = format!("http://127.0.0.1:{port}/");
    for extra in [None, Some("--ignore-robots")] {
        let mut args = vec![url.clone()];
        args.extend(extra.map(String::from));
        let out = tokio::task::spawn_blocking(move || run_cli(args))
            .await
            .unwrap();
        assert_eq!(out.status.code(), Some(1));
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("Connection refused"), "{stderr}");
        assert!(stderr.contains("no pages could be fetched"), "{stderr}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn cli_says_why_the_start_page_was_skipped() {
    let f = start_server().await;
    for (path, why) in [
        ("/private/hidden", "robots.txt disallows"),
        ("/gone.txt", "404"),
        ("/notes.txt", "text/plain"),
    ] {
        let args = vec![format!("http://127.0.0.1:{}{path}", f.port)];
        let out = tokio::task::spawn_blocking(move || run_cli(args))
            .await
            .unwrap();
        assert_eq!(out.status.code(), Some(1));
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains(why), "{path}: {stderr}");
    }
}

/// A fake HTTP proxy. Logs the request line and Proxy-Authorization of each
/// request, answers plain requests itself and refuses CONNECT tunnels, so
/// nothing is fetched from the target address.
async fn start_fake_proxy() -> (u16, Arc<Mutex<Vec<String>>>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let log: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = log.clone();
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let seen = seen.clone();
            tokio::spawn(async move {
                let mut head = Vec::new();
                let mut buf = [0u8; 4096];
                while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                    match sock.read(&mut buf).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => head.extend_from_slice(&buf[..n]),
                    }
                }
                let head = String::from_utf8_lossy(&head).to_string();
                let mut lines = head.lines();
                let first = lines.next().unwrap_or_default().to_string();
                let auth = lines
                    .filter_map(|l| l.split_once(':'))
                    .find(|(k, _)| k.eq_ignore_ascii_case("proxy-authorization"))
                    .map(|(_, v)| v.trim().to_string());
                seen.lock().unwrap().push(format!("{first} {auth:?}"));
                let resp: &[u8] = if first.starts_with("CONNECT ") {
                    b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n"
                } else if first.contains("/robots.txt ") {
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                } else {
                    b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 19\r\nConnection: close\r\n\r\n<p>proxiedword</p>\n"
                };
                let _ = sock.write_all(resp).await;
            });
        }
    });
    (port, log)
}

#[tokio::test]
async fn proxy_authorization_goes_to_the_proxy() {
    let (port, log) = start_fake_proxy().await;
    for target in ["http://127.0.0.2:9/", "https://127.0.0.2:9/"] {
        let mut cfg = Config::new(Url::parse(target).unwrap());
        cfg.proxy = Some(format!("http://127.0.0.1:{port}"));
        cfg.headers = vec!["Proxy-Authorization: Basic secret".into()];
        let r = crawl(&cfg).await.unwrap();
        assert_eq!(has(&r, "proxiedword"), target.starts_with("http:"));
    }
    let log = log.lock().unwrap();
    assert!(log.len() >= 3, "{log:?}");
    for line in log.iter() {
        assert!(line.ends_with("Some(\"Basic secret\")"), "{log:?}");
    }
    // the https target is reached through a tunnel that must carry the header
    assert!(
        log.iter().any(|l| l.starts_with("CONNECT 127.0.0.2:9 ")),
        "{log:?}"
    );
}

/// Serves `robots` as the raw response for /robots.txt and a small page for
/// anything else. Returns the port and the request lines seen.
async fn start_robots_server(robots: &'static [u8]) -> (u16, Arc<Mutex<Vec<String>>>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let log: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = log.clone();
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let seen = seen.clone();
            tokio::spawn(async move {
                let mut req = [0u8; 4096];
                let n = sock.read(&mut req).await.unwrap_or(0);
                let first = String::from_utf8_lossy(&req[..n])
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .to_string();
                let resp: &[u8] = if first.starts_with("GET /robots") {
                    robots
                } else {
                    b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 16\r\nConnection: close\r\n\r\n<p>pageword</p>\n"
                };
                seen.lock().unwrap().push(first);
                let _ = sock.write_all(resp).await;
            });
        }
    });
    (port, log)
}

async fn crawl_with_robots(robots: &'static [u8]) -> (CrawlResult, Vec<String>) {
    let (port, log) = start_robots_server(robots).await;
    let mut cfg = Config::new(Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap());
    cfg.depth = 0;
    let r = crawl(&cfg).await.unwrap();
    let log = log.lock().unwrap().clone();
    (r, log)
}

#[tokio::test]
async fn robots_txt_server_error_disallows_the_site() {
    let (r, log) = crawl_with_robots(
        b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(r.pages.is_empty());
    assert_eq!(log, ["GET /robots.txt HTTP/1.1"]);
}

#[tokio::test]
async fn robots_txt_without_usable_answer_allows_the_site() {
    for robots in [
        // a redirect without a Location
        &b"HTTP/1.1 302 Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"[..],
        // a redirect to a non-http URL
        b"HTTP/1.1 302 Found\r\nLocation: ftp://127.0.0.1/robots.txt\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        // not found
        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
    ] {
        let (r, _) = crawl_with_robots(robots).await;
        assert_eq!(r.pages.len(), 1, "{}", String::from_utf8_lossy(robots));
        assert!(has(&r, "pageword"));
    }
}

#[tokio::test]
async fn robots_txt_cut_off_by_a_network_error_disallows_the_site() {
    // The body ends before its Content-Length. Like a failed request, that's
    // a network error, so the site counts as disallowed (RFC 9309, 2.3.1.4).
    let (r, log) = crawl_with_robots(
        b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 1000\r\nConnection: close\r\n\r\nUser-agent: *\nAllow: /\n",
    )
    .await;
    assert!(r.pages.is_empty());
    assert_eq!(log, ["GET /robots.txt HTTP/1.1"]);
}

#[tokio::test]
async fn robots_txt_redirects_are_limited() {
    // redirects to itself forever: given up after five, as if there were none
    let (r, log) = crawl_with_robots(
        b"HTTP/1.1 301 Moved Permanently\r\nLocation: /robots.txt\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(has(&r, "pageword"));
    assert_eq!(log.iter().filter(|l| l.contains("/robots.txt")).count(), 6);
}

#[tokio::test]
async fn redirect_without_location_is_skipped() {
    let f = start_server().await;
    let mut cfg = config(&f);
    cfg.start = Url::parse(&format!("http://127.0.0.1:{}/no-location", f.port)).unwrap();
    let r = crawl(&cfg).await.unwrap();
    assert!(r.pages.is_empty());
    assert_eq!(paths(&f), ["/robots.txt", "/no-location"]);
}

#[tokio::test]
async fn unusable_redirect_locations_are_skipped() {
    for location in [
        // not visible ASCII, so not a usable header value
        &b"/caf\xe9"[..],
        // can't be parsed as a URL
        b"http://[bad/",
        // not http(s)
        b"mailto:a@example.test",
    ] {
        let mut resp = b"HTTP/1.1 302 Found\r\nLocation: ".to_vec();
        resp.extend_from_slice(location);
        resp.extend_from_slice(b"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        let resp: &'static [u8] = resp.leak();
        let (port, log) = start_raw_server(resp).await;
        let args = vec![
            format!("http://127.0.0.1:{port}/"),
            "--ignore-robots".into(),
        ];
        let out = tokio::task::spawn_blocking(move || run_cli(args))
            .await
            .unwrap();
        assert_eq!(out.status.code(), Some(1));
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("without a usable Location"), "{stderr}");
        assert_eq!(log.lock().unwrap().len(), 1);
    }
}

/// Answers every request with `resp` and logs the request lines.
async fn start_raw_server(resp: &'static [u8]) -> (u16, Arc<Mutex<Vec<String>>>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let log: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = log.clone();
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let seen = seen.clone();
            tokio::spawn(async move {
                let mut req = [0u8; 4096];
                let n = sock.read(&mut req).await.unwrap_or(0);
                let first = String::from_utf8_lossy(&req[..n]);
                seen.lock()
                    .unwrap()
                    .push(first.lines().next().unwrap_or_default().to_string());
                let _ = sock.write_all(resp).await;
            });
        }
    });
    (port, log)
}

#[tokio::test]
async fn long_redirect_chains_are_cut_off() {
    let f = start_server().await;
    let mut cfg = config(&f);
    cfg.start = Url::parse(&format!("http://127.0.0.1:{}/chain/0", f.port)).unwrap();
    let r = crawl(&cfg).await.unwrap();
    assert!(r.pages.is_empty());
    // the first request plus ten redirects
    let chain: Vec<_> = paths(&f)
        .into_iter()
        .filter(|p| p.starts_with("/chain/"))
        .collect();
    assert_eq!(chain.len(), 11, "{chain:?}");
    assert_eq!(chain.last().unwrap(), "/chain/10");
}

#[tokio::test]
async fn only_http_start_urls_are_crawled() {
    let cfg = Config::new(Url::parse("ftp://127.0.0.1/").unwrap());
    let err = crawl(&cfg).await.unwrap_err();
    assert!(err.to_string().contains("only http and https"), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn cli_verbose_reports_redirects_and_cut_off_pages() {
    let f = start_server().await;
    let args = vec![format!("http://127.0.0.1:{}/", f.port), "-v".into()];
    let out = tokio::task::spawn_blocking(move || run_cli(args))
        .await
        .unwrap();
    assert!(out.status.success());
    // -v goes to stdout, like CeWL's
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let base = format!("http://127.0.0.1:{}", f.port);
    for line in [
        format!("{base}/moved redirected to {base}/redirected"),
        format!("skipped http://localhost:{}/offsite: offsite link", f.port),
        format!(
            "skipped {base}/to-offsite: redirected offsite to http://localhost:{}/offsite",
            f.port
        ),
        format!("robots.txt disallows {base}/private/hidden"),
        format!("skipped {base}/notes.txt: content type text/plain"),
    ] {
        assert!(stdout.lines().any(|l| l == line), "{line}\n{stdout}");
    }

    let port = start_endless_server().await;
    let args = vec![
        format!("http://127.0.0.1:{port}/"),
        "-v".into(),
        "-d".into(),
        "0".into(),
    ];
    let out = tokio::task::spawn_blocking(move || run_cli(args))
        .await
        .unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("/: only read the first 10485760 bytes"),
        "{stdout}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn cli_uses_proxy_environment_variables() {
    let (port, log) = start_fake_proxy().await;
    let out = tokio::task::spawn_blocking(move || {
        command()
            .env("HTTP_PROXY", format!("http://127.0.0.1:{port}"))
            .args(["http://127.0.0.2:9/", "-d", "0"])
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout), "proxiedword\n");
    let log = log.lock().unwrap();
    assert!(
        log.iter()
            .any(|l| l.starts_with("GET http://127.0.0.2:9/ ")),
        "{log:?}"
    );
}

/// Serves a start page linking to a page that never answers, so a crawl is
/// still running when it gets a signal.
async fn start_stalling_server(start_stalls: bool) -> u16 {
    let app = Router::new()
        .route(
            "/",
            get(move || async move {
                if start_stalls {
                    tokio::time::sleep(Duration::from_secs(300)).await;
                }
                Html(r#"<p>Gathered harvest words</p><a href="/stall">next</a>"#)
            }),
        )
        .route(
            "/big",
            get(|| async {
                // more words than a pipe holds, so writing them blocks
                // until someone reads
                let words: String = (0..30_000u32)
                    .map(|n| {
                        let w: String = n
                            .to_string()
                            .bytes()
                            .map(|d| char::from(b'a' + d - b'0'))
                            .collect();
                        format!("word{w} ")
                    })
                    .collect();
                Html(format!(r#"<p>{words}</p><a href="/stall">next</a>"#))
            }),
        )
        .route(
            "/stall",
            get(|| async {
                tokio::time::sleep(Duration::from_secs(300)).await;
                Html("<p>neverword</p>")
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    port
}

/// Runs the CLI with `-v`, sends `signal` once it has asked for `wait_for`,
/// and returns its output.
fn interrupt_cli(args: Vec<String>, wait_for: &str, signal: &str) -> std::process::Output {
    interrupt_cmd(command(), args, wait_for, signal)
}

fn interrupt_cmd(
    mut cmd: std::process::Command,
    args: Vec<String>,
    wait_for: &str,
    signal: &str,
) -> std::process::Output {
    use std::io::{BufRead, BufReader, Read};
    use std::process::Stdio;
    let mut child = cmd
        .args(args)
        .arg("-v")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // -v progress comes on stdout; the words follow it there
    let mut progress = BufReader::new(child.stdout.take().unwrap());
    let mut seen = String::new();
    loop {
        let mut line = String::new();
        assert!(progress.read_line(&mut line).unwrap() > 0, "{seen}");
        seen.push_str(&line);
        if line.starts_with("fetching ") && line.contains(wait_for) {
            break;
        }
    }
    for signal in signal.split(',') {
        let status = std::process::Command::new("kill")
            .args([signal, &child.id().to_string()])
            .status()
            .unwrap();
        assert!(status.success());
        std::thread::sleep(Duration::from_millis(500));
    }
    // the stalled request would take 300 s; the signal has to end the run
    let (tx, rx) = std::sync::mpsc::channel();
    let pid = child.id();
    std::thread::spawn(move || {
        if rx.recv_timeout(Duration::from_secs(20)).is_err() {
            let _ = std::process::Command::new("kill")
                .args(["-KILL", &pid.to_string()])
                .status();
        }
    });
    let mut rest = Vec::new();
    progress.read_to_end(&mut rest).unwrap();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut seen)
        .unwrap();
    let status = child.wait().unwrap();
    let _ = tx.send(());
    // Returned with the stderr text: the progress lines, so that stdout only
    // has the words.
    let mut stdout = Vec::new();
    for line in rest.split_inclusive(|&b| b == b'\n') {
        let text = String::from_utf8_lossy(line);
        if text.starts_with("fetching ")
            || text.starts_with("skipped ")
            || text.contains(" unique words, ")
        {
            seen.push_str(&text);
        } else {
            stdout.extend_from_slice(line);
        }
    }
    std::process::Output {
        status,
        stdout,
        stderr: seen.into_bytes(),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn cli_sigint_writes_the_words_found_so_far() {
    let port = start_stalling_server(false).await;
    let url = format!("http://127.0.0.1:{port}/");
    let out = tokio::task::spawn_blocking(move || {
        interrupt_cli(vec![url, "--ignore-robots".into()], "/stall", "-INT")
    })
    .await
    .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(130), "{stderr}");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "Gathered\nharvest\nnext\nwords\n"
    );
    assert!(stderr.contains("interrupted"), "{stderr}");
}

#[tokio::test(flavor = "multi_thread")]
async fn cli_sigterm_still_writes_the_output_file() {
    let port = start_stalling_server(false).await;
    let url = format!("http://127.0.0.1:{port}/");
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("sigterm");
    std::fs::create_dir_all(&dir).unwrap();
    let words = dir.join("words.txt");
    let emails = dir.join("emails.txt");
    std::fs::write(&words, "old contents\n").unwrap();
    let args = vec![
        url,
        "--ignore-robots".into(),
        "-c".into(),
        "-w".into(),
        words.display().to_string(),
        "--email-file".into(),
        emails.display().to_string(),
    ];
    let out = tokio::task::spawn_blocking(move || interrupt_cli(args, "/stall", "-TERM"))
        .await
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(143), "{stderr}");
    assert!(out.stdout.is_empty());
    assert_eq!(
        std::fs::read_to_string(&words).unwrap(),
        "Gathered, 1\nharvest, 1\nnext, 1\nwords, 1\n"
    );
    assert_eq!(std::fs::read_to_string(&emails).unwrap(), "");
}

#[tokio::test(flavor = "multi_thread")]
async fn cli_interrupt_before_any_page_leaves_files_alone() {
    let port = start_stalling_server(true).await;
    let url = format!("http://127.0.0.1:{port}/");
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("sigint-early");
    std::fs::create_dir_all(&dir).unwrap();
    let words = dir.join("words.txt");
    std::fs::write(&words, "old contents\n").unwrap();
    let args = vec![
        url,
        "--ignore-robots".into(),
        "-w".into(),
        words.display().to_string(),
    ];
    let out = tokio::task::spawn_blocking(move || interrupt_cli(args, "/ ", "-INT"))
        .await
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(130), "{stderr}");
    assert!(stderr.contains("interrupted"), "{stderr}");
    assert!(!stderr.contains("no pages could be fetched"), "{stderr}");
    assert_eq!(std::fs::read_to_string(&words).unwrap(), "old contents\n");
}

#[tokio::test]
async fn crawl_until_keeps_what_was_found_when_stopped() {
    let port = start_stalling_server(false).await;
    let mut cfg = Config::new(Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap());
    cfg.robots = false;
    cfg.env_proxy = false;
    let stop = tokio::time::sleep(Duration::from_secs(2));
    let started = Instant::now();
    let r = cewl_rs::crawl::crawl_until(&cfg, stop).await.unwrap();
    assert!(started.elapsed() < Duration::from_secs(30));
    assert!(r.interrupted);
    assert_eq!(r.pages.len(), 1);
    assert!(has(&r, "harvest") && !has(&r, "neverword"));

    // a crawl that finishes first isn't marked as interrupted
    let f = start_server().await;
    let mut cfg = config(&f);
    cfg.env_proxy = false;
    cfg.depth = 0;
    let r = cewl_rs::crawl::crawl_until(&cfg, std::future::pending())
        .await
        .unwrap();
    assert!(!r.interrupted && r.pages.len() == 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn cli_sigint_ignored_at_start_stays_ignored() {
    use std::os::unix::process::CommandExt;
    let port = start_stalling_server(false).await;
    let url = format!("http://127.0.0.1:{port}/");
    let mut cmd = command();
    // like `cewl-rs ... &` in a shell script
    // SAFETY: only calls signal(2), which is async-signal-safe.
    unsafe {
        cmd.pre_exec(|| {
            libc::signal(libc::SIGINT, libc::SIG_IGN);
            Ok(())
        });
    }
    let out = tokio::task::spawn_blocking(move || {
        interrupt_cmd(
            cmd,
            vec![url, "--ignore-robots".into()],
            "/stall",
            "-INT,-TERM",
        )
    })
    .await
    .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    // SIGINT did nothing, SIGTERM stopped the crawl
    assert_eq!(out.status.code(), Some(143), "{stderr}");
    assert_eq!(stderr.matches("interrupted").count(), 1, "{stderr}");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "Gathered\nharvest\nnext\nwords\n"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn cli_unwritable_output_fails_before_crawling() {
    let f = start_server().await;
    let url = format!("http://127.0.0.1:{}/", f.port);
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("unwritable");
    std::fs::create_dir_all(&dir).unwrap();
    let missing = dir
        .join("no-such-dir")
        .join("out.txt")
        .display()
        .to_string();
    let good = dir.join("words.txt").display().to_string();
    for flags in [
        vec!["-w", missing.as_str()],
        vec!["-w", good.as_str(), "--email-file", missing.as_str()],
    ] {
        let mut args = vec![url.clone()];
        args.extend(flags.iter().map(|s| s.to_string()));
        let out = tokio::task::spawn_blocking(move || run_cli(args))
            .await
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{stderr}");
        assert!(stderr.contains("can't create"), "{stderr}");
        assert!(out.stdout.is_empty());
        // nothing was fetched, and no empty words file was left behind
        assert!(paths(&f).is_empty(), "{:?}", paths(&f));
        assert!(!std::path::Path::new(&good).exists());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn cli_failed_crawl_leaves_output_files_as_they_were() {
    // a port nothing listens on
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("failed-crawl");
    std::fs::create_dir_all(&dir).unwrap();
    let words = dir.join("words.txt");
    let emails = dir.join("emails.txt");
    let _ = std::fs::remove_file(&words);
    std::fs::write(&emails, "old@example.test\n").unwrap();
    let args = vec![
        format!("http://127.0.0.1:{port}/"),
        "-w".into(),
        words.display().to_string(),
        "--email-file".into(),
        emails.display().to_string(),
    ];
    let out = tokio::task::spawn_blocking(move || run_cli(args))
        .await
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("no pages could be fetched"), "{stderr}");
    assert!(!words.exists());
    assert_eq!(
        std::fs::read_to_string(&emails).unwrap(),
        "old@example.test\n"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn cli_output_replaces_a_longer_file() {
    let f = start_server().await;
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("replace-output");
    std::fs::create_dir_all(&dir).unwrap();
    let words = dir.join("words.txt");
    std::fs::write(&words, "x\n".repeat(10_000)).unwrap();
    let args = vec![
        format!("http://127.0.0.1:{}/about", f.port),
        "-d".into(),
        "0".into(),
        "-w".into(),
        words.display().to_string(),
    ];
    let out = tokio::task::spawn_blocking(move || run_cli(args))
        .await
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = std::fs::read_to_string(&words).unwrap();
    assert!(
        text.starts_with("About\n") && !text.contains("x\n"),
        "{text}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn cli_second_signal_exits_at_once() {
    let port = start_stalling_server(false).await;
    let url = format!("http://127.0.0.1:{port}/big");
    // stdout isn't read until both signals are sent, so the first one
    // leaves the program stuck writing the words
    let started = Instant::now();
    let out = tokio::task::spawn_blocking(move || {
        interrupt_cli(vec![url, "--ignore-robots".into()], "/stall", "-INT,-INT")
    })
    .await
    .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(130), "{stderr}");
    assert!(started.elapsed() < Duration::from_secs(15), "{stderr}");
    assert!(
        stderr.contains("interrupted, writing the words"),
        "{stderr}"
    );
    // cut off part way through the 30000 words
    let lines = out.stdout.iter().filter(|&&b| b == b'\n').count();
    assert!(lines > 0 && lines < 30_000, "{lines} lines");
}

#[tokio::test(flavor = "multi_thread")]
async fn cli_crawls_normally_with_both_signals_ignored() {
    use std::os::unix::process::CommandExt;
    let f = start_server().await;
    let url = format!("http://127.0.0.1:{}/about", f.port);
    let mut cmd = command();
    // SAFETY: only calls signal(2), which is async-signal-safe.
    unsafe {
        cmd.pre_exec(|| {
            libc::signal(libc::SIGINT, libc::SIG_IGN);
            libc::signal(libc::SIGTERM, libc::SIG_IGN);
            Ok(())
        });
    }
    cmd.args([url.as_str(), "-d", "0"]);
    let out = tokio::task::spawn_blocking(move || cmd.output().unwrap())
        .await
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(!stderr.contains("interrupted"), "{stderr}");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.starts_with("About\n"), "{stdout}");
}

#[tokio::test(flavor = "multi_thread")]
async fn cli_output_to_dev_stdout_works_with_a_pipe() {
    let f = start_server().await;
    let args = vec![
        format!("http://127.0.0.1:{}/about", f.port),
        "-d".into(),
        "0".into(),
        "-w".into(),
        "/dev/stdout".into(),
    ];
    // output() reads stdout through a pipe, which can't be truncated
    let out = tokio::task::spawn_blocking(move || run_cli(args))
        .await
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).starts_with("About\n"));
}

/// A tiny PDF with its author and creator in the info dictionary.
fn pdf_fixture() -> Vec<u8> {
    b"%PDF-1.4\n1 0 obj\n<< /Title (Plan) /Author (Paula Pdf) /Creator (Writer 7) >>\nendobj\n\
      trailer\n<< /Info 1 0 R >>\n%%EOF\n"
        .to_vec()
}

/// A docx with only docProps/core.xml, which is all -a reads.
fn docx_fixture() -> Vec<u8> {
    use std::io::Write;
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    zip.start_file("docProps/core.xml", opts).unwrap();
    zip.write_all(
        br#"<cp:coreProperties xmlns:cp="c" xmlns:dc="d"><dc:creator>Dora Docx</dc:creator>
            <cp:lastModifiedBy>Lee Lastsaved</cp:lastModifiedBy></cp:coreProperties>"#,
    )
    .unwrap();
    zip.finish().unwrap().into_inner()
}

/// An Office 97 file holding a SummaryInformation stream with an author.
fn doc_fixture() -> Vec<u8> {
    use std::io::Write;
    // one section: the code page (1252) and PIDSI_AUTHOR as a VT_LPSTR
    let name = b"Olga Ole\0\0\0\0";
    let mut section = Vec::new();
    section.extend_from_slice(&(8 + 16 + 8 + 8 + name.len() as u32).to_le_bytes());
    section.extend_from_slice(&2u32.to_le_bytes());
    for (id, offset) in [(1u32, 24u32), (4, 32)] {
        section.extend_from_slice(&id.to_le_bytes());
        section.extend_from_slice(&offset.to_le_bytes());
    }
    section.extend_from_slice(&2u32.to_le_bytes());
    section.extend_from_slice(&1252u32.to_le_bytes());
    section.extend_from_slice(&0x1Eu32.to_le_bytes());
    section.extend_from_slice(&(name.len() as u32).to_le_bytes());
    section.extend_from_slice(name);
    let mut stream = vec![0xFE, 0xFF, 0, 0, 0, 0, 0, 0];
    stream.extend_from_slice(&[0; 16]);
    stream.extend_from_slice(&1u32.to_le_bytes());
    stream.extend_from_slice(&[0; 16]);
    stream.extend_from_slice(&48u32.to_le_bytes());
    stream.extend_from_slice(&section);

    let mut cfb = cfb::CompoundFile::create(std::io::Cursor::new(Vec::new())).unwrap();
    cfb.create_stream("\u{5}SummaryInformation")
        .unwrap()
        .write_all(&stream)
        .unwrap();
    cfb.flush().unwrap();
    cfb.into_inner().into_inner()
}

/// A site linking to documents, for -a. Logs each path requested.
async fn start_doc_server() -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let log: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = log.clone();
    let app = Router::new().fallback(get(move |req: Request| {
        let seen = seen.clone();
        async move {
            let path = req.uri().path().to_string();
            seen.lock().unwrap().push(path.clone());
            let doc = |ct: &'static str, body: Vec<u8>| ([(header::CONTENT_TYPE, ct)], body);
            match path.as_str() {
                "/robots.txt" => "User-agent: *\nDisallow: /private/\n".into_response(),
                "/" => Html(format!(
                    r#"<p>Documents page</p>
                    <a href="/files/plan.pdf">plan</a>
                    <a href="/files/notes.docx">notes</a>
                    <a href="/files/old.doc">old</a>
                    <a href="/download?id=7">by type</a>
                    <a href="/files/broken.pdf">broken</a>
                    <a href="/private/secret.pdf">secret</a>
                    <a href="http://localhost:{port}/files/away.pdf">away</a>"#
                ))
                .into_response(),
                "/files/plan.pdf" => doc("application/octet-stream", pdf_fixture()).into_response(),
                "/files/notes.docx" => doc(
                    "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
                    docx_fixture(),
                )
                .into_response(),
                "/files/old.doc" => doc("application/msword", doc_fixture()).into_response(),
                "/download" => doc(
                    "application/pdf",
                    b"%PDF-1.4 << /Author (Typed Author) >>".to_vec(),
                )
                .into_response(),
                "/files/broken.pdf" => {
                    doc("application/pdf", b"%PDF-1.4 (((".to_vec()).into_response()
                }
                "/private/secret.pdf" | "/files/away.pdf" => doc(
                    "application/pdf",
                    b"%PDF-1.4 << /Author (Never Seen) >>".to_vec(),
                )
                .into_response(),
                _ => StatusCode::NOT_FOUND.into_response(),
            }
        }
    }));
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (port, log)
}

fn doc_config(port: u16) -> Config {
    let mut cfg = Config::new(Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap());
    cfg.meta = true;
    cfg
}

#[tokio::test]
async fn meta_from_linked_documents() {
    let (port, log) = start_doc_server().await;
    let r = crawl(&doc_config(port)).await.unwrap();
    let names: Vec<_> = r.meta.iter().map(String::as_str).collect();
    assert_eq!(
        names,
        [
            "Dora Docx",
            "Lee Lastsaved",
            "Olga Ole",
            "Paula Pdf",
            "Typed Author",
            "Writer 7"
        ]
    );
    // the broken PDF is read too, it just has nothing in it
    assert_eq!(r.documents, 5);
    // documents aren't pages, and their text isn't added to the words
    assert_eq!(r.pages.len(), 1);
    assert!(!r.words.keys().any(|w| w.contains("Paula")));
    // robots.txt and the offsite rule apply to document links too
    let log = log.lock().unwrap();
    assert!(
        !log.iter()
            .any(|p| p.contains("secret") || p.contains("away"))
    );
}

#[tokio::test]
async fn documents_are_skipped_without_meta() {
    let (port, _) = start_doc_server().await;
    let mut cfg = doc_config(port);
    cfg.meta = false;
    let r = crawl(&cfg).await.unwrap();
    assert!(r.meta.is_empty());
    assert_eq!(r.documents, 0);
    assert_eq!(r.pages.len(), 1);
}

#[tokio::test]
async fn path_filters_apply_to_documents() {
    let (port, log) = start_doc_server().await;
    let mut cfg = doc_config(port);
    cfg.exclude = std::collections::HashSet::from(["/files/notes.docx".to_string()]);
    cfg.allowed = Some(regex::Regex::new("^/files/|^/$").unwrap());
    let r = crawl(&cfg).await.unwrap();
    assert!(!r.meta.contains("Dora Docx"));
    assert!(!r.meta.contains("Typed Author"));
    assert!(r.meta.contains("Paula Pdf"));
    let log = log.lock().unwrap();
    assert!(
        !log.iter()
            .any(|p| p == "/files/notes.docx" || p == "/download")
    );
}

#[tokio::test]
async fn meta_on_the_command_line() {
    let (port, _) = start_doc_server().await;
    let url = format!("http://127.0.0.1:{port}/");

    // after the words, under a header, as CeWL lists it
    let out = tokio::task::spawn_blocking({
        let url = url.clone();
        move || command().args(["-a", "-d", "1", &url]).output().unwrap()
    })
    .await
    .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(
        stdout.ends_with(
            "\nMeta data found:\nDora Docx\nLee Lastsaved\nOlga Ole\nPaula Pdf\nTyped Author\nWriter 7\n"
        ),
        "{stdout}"
    );

    // --meta_file (CeWL's spelling) implies -a and takes the list off stdout
    let dir = std::env::temp_dir().join(format!("cewl-rs-meta-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("meta.txt");
    let out = tokio::task::spawn_blocking({
        let (url, file) = (url.clone(), file.clone());
        move || {
            command()
                .args(["--meta_file", file.to_str().unwrap(), &url])
                .output()
                .unwrap()
        }
    })
    .await
    .unwrap();
    assert!(out.status.success());
    assert!(!String::from_utf8_lossy(&out.stdout).contains("Meta data"));
    let listed = std::fs::read_to_string(&file).unwrap();
    assert_eq!(listed.lines().count(), 6);
    assert!(listed.starts_with("Dora Docx\n"));
    std::fs::remove_dir_all(&dir).unwrap();

    // in the JSON as "metadata"
    let out = tokio::task::spawn_blocking(move || {
        command().args(["-a", "--json", &url]).output().unwrap()
    })
    .await
    .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["metadata"].as_array().unwrap().len(), 6);
    assert_eq!(v["pages"], 1);
}

#[tokio::test]
async fn no_words_with_meta() {
    let (port, _) = start_doc_server().await;
    let url = format!("http://127.0.0.1:{port}/");
    let names = "Dora Docx\nLee Lastsaved\nOlga Ole\nPaula Pdf\nTyped Author\nWriter 7\n";
    let run = |args: Vec<String>| async move {
        let out = tokio::task::spawn_blocking(move || command().args(args).output().unwrap())
            .await
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    // -n -a: only the names, with nothing before them to need a header
    let out = run(vec![
        "-n".into(),
        "-a".into(),
        "-d".into(),
        "1".into(),
        url.clone(),
    ])
    .await;
    assert_eq!(out, names);
    // -n -e -a: the emails come first without a header, so the names keep theirs
    let out = run(vec![
        "-n".into(),
        "-e".into(),
        "-a".into(),
        "-d".into(),
        "1".into(),
        url,
    ])
    .await;
    assert!(
        out.ends_with(&format!("\nMeta data found:\n{names}")),
        "{out}"
    );
    assert!(!out.contains("Email addresses found"), "{out}");
}

#[tokio::test]
async fn lists_get_their_header_after_verbose_progress() {
    let (port, _) = start_doc_server().await;
    let url = format!("http://127.0.0.1:{port}/");
    let run = |args: Vec<&str>| {
        let mut args: Vec<String> = args.into_iter().map(String::from).collect();
        args.push(url.clone());
        async move {
            let out = tokio::task::spawn_blocking(move || command().args(args).output().unwrap())
                .await
                .unwrap();
            assert!(out.status.success());
            String::from_utf8(out.stdout).unwrap()
        }
    };
    let names = "Dora Docx\nLee Lastsaved\nOlga Ole\nPaula Pdf\nTyped Author\nWriter 7\n";
    // the progress comes first, so the names need their header, as in CeWL
    let out = run(vec!["-v", "-n", "-a", "-d", "1"]).await;
    assert!(out.starts_with("fetching "), "{out}");
    assert!(
        out.ends_with(&format!("\nMeta data found:\n{names}")),
        "{out}"
    );
    let out = run(vec!["-v", "-n", "-e", "-d", "1"]).await;
    assert!(out.ends_with("\n\nEmail addresses found:\n"), "{out}");
    // with --json the progress is on stderr
    let out = run(vec!["-v", "-n", "-a", "--json"]).await;
    assert!(out.starts_with('{'), "{out}");
}

#[tokio::test]
async fn meta_header_after_emails_with_write() {
    let (port, _) = start_doc_server().await;
    let url = format!("http://127.0.0.1:{port}/");
    let dir = std::env::temp_dir().join(format!("cewl-rs-meta-w-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("words.txt");
    let args = vec![
        "-e".to_string(),
        "-a".into(),
        "-d".into(),
        "1".into(),
        "-w".into(),
        file.to_str().unwrap().into(),
        url,
    ];
    let out = tokio::task::spawn_blocking(move || command().args(args).output().unwrap())
        .await
        .unwrap();
    assert!(out.status.success());
    let out = String::from_utf8(out.stdout).unwrap();
    // the words are in the file, so the emails need no header, but the
    // names that follow them do
    assert!(!out.contains("Email addresses found"), "{out}");
    let names = "Dora Docx\nLee Lastsaved\nOlga Ole\nPaula Pdf\nTyped Author\nWriter 7\n";
    assert!(
        out.ends_with(&format!("\nMeta data found:\n{names}")),
        "{out}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn cli_exclude_and_allowed() {
    let f = start_server().await;
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("exclude");
    std::fs::create_dir_all(&dir).unwrap();
    let list = dir.join(format!("list-{}.txt", f.port));
    // blank lines and surrounding spaces are ignored, CRLF too
    std::fs::write(&list, "  /about \r\n\n/level1\n").unwrap();
    let url = format!("http://127.0.0.1:{}/", f.port);
    let (u, l) = (url.clone(), list.to_str().unwrap().to_string());
    let out = tokio::task::spawn_blocking(move || {
        run_cli(vec!["--exclude".into(), l, "-d".into(), "1".into(), u])
    })
    .await
    .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("Welcome") && !stdout.contains("levelonetext"));
    assert!(!stdout.contains("café"), "{stdout}");

    // the start page itself: says why, and fails as nothing was fetched
    let u = url.clone();
    let out = tokio::task::spawn_blocking(move || {
        run_cli(vec!["--allowed".into(), "^/about$".into(), u])
    })
    .await
    .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(&format!("skipped {url}: path doesn't match --allowed")),
        "{stderr}"
    );

    // a missing exclude file and a bad regex
    let missing = dir.join("missing.txt").to_str().unwrap().to_string();
    let u = url.clone();
    let out = tokio::task::spawn_blocking(move || run_cli(vec!["--exclude".into(), missing, u]))
        .await
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("exclude file"));
    let out =
        tokio::task::spawn_blocking(move || run_cli(vec!["--allowed".into(), "(".into(), url]))
            .await
            .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("--allowed"));
}

#[tokio::test(flavor = "multi_thread")]
async fn cli_basic_auth_stays_on_the_start_host() {
    let (other_port, other_log) = start_header_logger("127.0.0.2", None).await;
    let other = format!("http://127.0.0.2:{other_port}");
    let (port, start_log) = start_header_logger("127.0.0.1", Some(other)).await;
    let args = vec![
        "-o".into(),
        "--auth_type".into(),
        "basic".into(),
        "--auth_user".into(),
        "alice".into(),
        "--auth_pass".into(),
        "s3cret".into(),
        format!("http://127.0.0.1:{port}/page"),
    ];
    let out = tokio::task::spawn_blocking(move || run_cli(args))
        .await
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("startword") && stdout.contains("otherword"));
    let start_log = start_log.lock().unwrap();
    assert!(
        start_log
            .iter()
            .all(|l| l.contains("authorization=Basic YWxpY2U6czNjcmV0")),
        "{start_log:?}"
    );
    let other_log = other_log.lock().unwrap();
    assert!(!other_log.is_empty());
    assert!(
        other_log.iter().all(|l| !l.contains("authorization")),
        "{other_log:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn cli_cewl_proxy_options() {
    let (port, log) = start_fake_proxy().await;
    let args = vec![
        "--proxy_host".into(),
        "127.0.0.1".into(),
        "--proxy_port".into(),
        port.to_string(),
        "--proxy_username".into(),
        "u".into(),
        "--proxy_password".into(),
        "p".into(),
        "-d".into(),
        "0".into(),
        "http://127.0.0.2:9/".into(),
    ];
    let out = tokio::task::spawn_blocking(move || run_cli(args))
        .await
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8(out.stdout).unwrap(), "proxiedword\n");
    let log = log.lock().unwrap();
    assert!(
        log.iter()
            .any(|l| l.starts_with("GET http://127.0.0.2:9/ ")
                && l.ends_with("Some(\"Basic dTpw\")")),
        "{log:?}"
    );
}

#[test]
fn argument_errors_found_after_parsing_exit_with_2() {
    for args in [
        &["--proxy-host", "a/b"][..],
        &[
            "--auth-type",
            "basic",
            "--auth-user",
            "u",
            "--auth-pass",
            "p",
            "-H",
            "Authorization: x",
        ],
    ] {
        // port 9 (discard) is never reached: the arguments fail first
        let out = command()
            .args(args)
            .arg("http://127.0.0.1:9/")
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2), "{args:?}");
    }
}

/// `/` links `/a` (slow) and `/b`; `/b` links `/c`. `/a` and `/c` have the
/// same body, which links `/d`, and `/c` links `/e` too, which links `/f`.
async fn start_slow_server() -> u16 {
    async fn page(req: Request) -> Response {
        let same = r#"<p>Sameword <a href="/d">d</a> <a href="/e">e</a></p>"#;
        match req.uri().path() {
            "/" => Html(r#"<a href="/a">a</a> <a href="/b">b</a>"#).into_response(),
            "/a" => {
                tokio::time::sleep(Duration::from_millis(500)).await;
                Html(same).into_response()
            }
            "/b" => Html(r#"<p>Bword <a href="/c">c</a></p>"#).into_response(),
            "/c" => Html(same).into_response(),
            "/d" => Html("<p>Dword</p>").into_response(),
            "/e" => Html(r#"<p>Eword <a href="/f">f</a></p>"#).into_response(),
            "/f" => Html("<p>Fword</p>").into_response(),
            _ => StatusCode::NOT_FOUND.into_response(),
        }
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        axum::serve(listener, Router::new().fallback(get(page)))
            .await
            .unwrap();
    });
    port
}

#[tokio::test]
async fn slow_pages_dont_change_the_words() {
    let port = start_slow_server().await;
    let mut cfg = Config::new(Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap());
    cfg.robots = false;
    // /c comes back before /a, but /a is the shallower copy, so its links
    // are followed
    cfg.depth = 2;
    let r = crawl(&cfg).await.unwrap();
    assert!(has(&r, "Dword") && has(&r, "Eword"), "{:?}", r.words);
    assert_eq!(r.words["Sameword"], 1);
    // /e is two links from / (through /a), not three (through /b and /c)
    cfg.depth = 3;
    let r = crawl(&cfg).await.unwrap();
    assert!(has(&r, "Fword"), "{:?}", r.words);
}
