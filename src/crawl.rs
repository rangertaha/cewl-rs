use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use reqwest::header::{CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue};
use tokio::task::JoinSet;
use tokio::time::Instant;
use url::Url;

use crate::extract;
use crate::robots::Robots;
use crate::words::{self, WordOptions};

#[derive(Debug, Clone)]
pub struct Config {
    pub start: Url,
    pub depth: usize,
    pub offsite: bool,
    pub max_pages: Option<usize>,
    pub concurrency: usize,
    pub delay: Duration,
    pub robots: bool,
    pub attrs: bool,
    pub words: WordOptions,
    pub user_agent: String,
    pub headers: Vec<String>,
    pub proxy: Option<String>,
    pub insecure: bool,
    pub timeout: Duration,
    pub verbose: bool,
}

impl Config {
    pub fn new(start: Url) -> Self {
        Self {
            start,
            depth: 2,
            offsite: false,
            max_pages: None,
            concurrency: 4,
            delay: Duration::ZERO,
            robots: true,
            attrs: false,
            words: WordOptions::default(),
            user_agent: default_user_agent(),
            headers: Vec::new(),
            proxy: None,
            insecure: false,
            timeout: Duration::from_secs(10),
            verbose: false,
        }
    }
}

pub fn default_user_agent() -> String {
    format!(
        "cewl-rs/{} (+https://github.com/rangertaha/cewl-rs)",
        env!("CARGO_PKG_VERSION")
    )
}

#[derive(Debug, Default)]
pub struct CrawlResult {
    pub words: HashMap<String, usize>,
    pub emails: BTreeSet<String>,
    pub pages: Vec<Url>,
}

struct PageData {
    final_url: Url,
    body_hash: u64,
    words: Vec<String>,
    emails: Vec<String>,
    links: Vec<Url>,
}

enum Outcome {
    Page(PageData),
    Skipped(String),
}

/// Spaces out request start times by a fixed delay, across all tasks.
struct Throttle {
    delay: Duration,
    next: Mutex<Instant>,
}

impl Throttle {
    async fn wait(&self) {
        if self.delay.is_zero() {
            return;
        }
        let at = {
            let mut next = self.next.lock().unwrap();
            let at = (*next).max(Instant::now());
            *next = at + self.delay;
            at
        };
        tokio::time::sleep_until(at).await;
    }
}

pub fn build_client(cfg: &Config) -> Result<reqwest::Client> {
    // ring builds fast and links statically on musl. It lacks post-quantum key
    // exchange, which doesn't matter for this tool. Errors only if a provider
    // is already installed.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();

    let mut headers = HeaderMap::new();
    for h in &cfg.headers {
        let (name, value) = h
            .split_once(':')
            .with_context(|| format!("header {h:?} should look like \"Name: value\""))?;
        let name = HeaderName::from_bytes(name.trim().as_bytes())
            .with_context(|| format!("invalid header name in {h:?}"))?;
        let value = HeaderValue::from_str(value.trim())
            .with_context(|| format!("invalid header value in {h:?}"))?;
        headers.append(name, value);
    }

    let mut builder = reqwest::Client::builder()
        .user_agent(&cfg.user_agent)
        .default_headers(headers)
        .timeout(cfg.timeout)
        .redirect(reqwest::redirect::Policy::limited(10))
        .tls_danger_accept_invalid_certs(cfg.insecure);
    if let Some(p) = &cfg.proxy {
        builder = builder.proxy(reqwest::Proxy::all(p).context("invalid proxy URL")?);
    }
    Ok(builder.build()?)
}

fn host_key(url: &Url) -> String {
    url.host_str().unwrap_or_default().to_ascii_lowercase()
}

fn origin_key(url: &Url) -> String {
    url.origin().ascii_serialization()
}

fn robots_path(url: &Url) -> String {
    match url.query() {
        Some(q) => format!("{}?{q}", url.path()),
        None => url.path().to_string(),
    }
}

async fn fetch_robots(
    client: &reqwest::Client,
    throttle: &Throttle,
    url: &Url,
    user_agent: &str,
    verbose: bool,
) -> Robots {
    let Ok(robots_url) = url.join("/robots.txt") else {
        return Robots::allow_all();
    };
    throttle.wait().await;
    match client.get(robots_url.clone()).send().await {
        Ok(resp) if resp.status().is_success() => match resp.text().await {
            Ok(body) => Robots::parse(&body, user_agent),
            Err(_) => Robots::allow_all(),
        },
        Ok(resp) if resp.status().is_server_error() => {
            eprintln!(
                "warning: {robots_url} returned {}, treating site as disallowed",
                resp.status()
            );
            Robots::disallow_all()
        }
        Ok(_) => Robots::allow_all(),
        Err(e) => {
            if verbose {
                eprintln!("warning: could not fetch {robots_url}: {e}");
            }
            Robots::disallow_all()
        }
    }
}

async fn fetch_page(
    client: reqwest::Client,
    throttle: Arc<Throttle>,
    url: Url,
    attrs: bool,
    opts: WordOptions,
) -> Result<Outcome> {
    throttle.wait().await;
    let resp = client.get(url).send().await?;
    let status = resp.status();
    if !status.is_success() {
        return Ok(Outcome::Skipped(format!("status {status}")));
    }
    let final_url = resp.url().clone();
    let content_type = resp
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("text/html")
        .to_ascii_lowercase();
    if !content_type.contains("html") {
        return Ok(Outcome::Skipped(format!("content type {content_type}")));
    }
    let body = resp.text().await?;
    let mut hasher = DefaultHasher::new();
    body.hash(&mut hasher);
    let body_hash = hasher.finish();

    let page = extract::parse_html(&body, &final_url, attrs);
    let words = page
        .text
        .iter()
        .flat_map(|t| words::tokenize(t, &opts))
        .collect();
    Ok(Outcome::Page(PageData {
        final_url,
        body_hash,
        words,
        emails: page.emails,
        links: page.links,
    }))
}

/// Crawls breadth-first from the start URL and counts words across all pages.
pub async fn crawl(cfg: &Config) -> Result<CrawlResult> {
    if !matches!(cfg.start.scheme(), "http" | "https") {
        bail!("only http and https URLs are supported");
    }
    let client = build_client(cfg)?;
    let throttle = Arc::new(Throttle {
        delay: cfg.delay,
        next: Mutex::new(Instant::now()),
    });
    let concurrency = cfg.concurrency.max(1);

    let mut hosts: HashSet<String> = HashSet::from([host_key(&cfg.start)]);
    let mut seen: HashSet<String> = HashSet::from([cfg.start.to_string()]);
    let mut queue: VecDeque<(Url, usize)> = VecDeque::from([(cfg.start.clone(), 0)]);
    let mut robots: HashMap<String, Robots> = HashMap::new();
    let mut inflight = JoinSet::new();
    let mut started = 0usize;
    let mut bodies: HashSet<u64> = HashSet::new();
    let mut result = CrawlResult::default();

    loop {
        while inflight.len() < concurrency && cfg.max_pages.is_none_or(|m| started < m) {
            let Some((url, depth)) = queue.pop_front() else {
                break;
            };
            if cfg.robots {
                let key = origin_key(&url);
                if !robots.contains_key(&key) {
                    let r =
                        fetch_robots(&client, &throttle, &url, &cfg.user_agent, cfg.verbose).await;
                    robots.insert(key.clone(), r);
                }
                if !robots[&key].allowed(&robots_path(&url)) {
                    if cfg.verbose {
                        eprintln!("robots.txt disallows {url}");
                    }
                    continue;
                }
            }
            if cfg.verbose {
                eprintln!("fetching {url} (depth {depth})");
            }
            started += 1;
            let task = fetch_page(
                client.clone(),
                throttle.clone(),
                url.clone(),
                cfg.attrs,
                cfg.words.clone(),
            );
            inflight.spawn(async move { (url, depth, task.await) });
        }

        let Some(joined) = inflight.join_next().await else {
            break;
        };
        let (url, depth, outcome) = joined.context("crawl task failed")?;
        let page = match outcome {
            Ok(Outcome::Page(p)) => p,
            Ok(Outcome::Skipped(why)) => {
                if cfg.verbose {
                    eprintln!("skipped {url}: {why}");
                }
                continue;
            }
            Err(e) => {
                eprintln!("error: {url}: {e}");
                continue;
            }
        };

        // Follow a redirect on the start page (e.g. to www.) without treating it as offsite.
        if depth == 0 {
            hosts.insert(host_key(&page.final_url));
        } else if !cfg.offsite && !hosts.contains(&host_key(&page.final_url)) {
            if cfg.verbose {
                eprintln!("skipped {url}: redirected offsite to {}", page.final_url);
            }
            continue;
        }
        seen.insert(page.final_url.to_string());
        // The same page under two URLs (e.g. / and /index.html) is only counted once.
        if !bodies.insert(page.body_hash) {
            if cfg.verbose {
                eprintln!("skipped {url}: same content as an earlier page");
            }
            continue;
        }

        for w in page.words {
            *result.words.entry(w).or_default() += 1;
        }
        result.emails.extend(page.emails);
        result.pages.push(page.final_url);

        if depth < cfg.depth {
            for link in page.links {
                if !cfg.offsite && !hosts.contains(&host_key(&link)) {
                    continue;
                }
                if seen.insert(link.to_string()) {
                    queue.push_back((link, depth + 1));
                }
            }
        }
    }

    Ok(result)
}

/// Words sorted by count (highest first), then alphabetically.
pub fn sorted_words(words: &HashMap<String, usize>) -> Vec<(&str, usize)> {
    let mut list: Vec<(&str, usize)> = words.iter().map(|(w, c)| (w.as_str(), *c)).collect();
    list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sort_by_count_then_word() {
        let words = HashMap::from([
            ("b".to_string(), 2),
            ("a".to_string(), 2),
            ("c".to_string(), 5),
        ]);
        assert_eq!(sorted_words(&words), [("c", 5), ("a", 2), ("b", 2)]);
    }

    #[test]
    fn robots_path_includes_query() {
        let u = Url::parse("http://x.test/a/b?q=1").unwrap();
        assert_eq!(robots_path(&u), "/a/b?q=1");
    }

    #[test]
    fn bad_header_is_an_error() {
        let mut cfg = Config::new(Url::parse("http://x.test/").unwrap());
        cfg.headers = vec!["NoColon".into()];
        assert!(build_client(&cfg).is_err());
        cfg.headers = vec!["X-Test: ok".into()];
        assert!(build_client(&cfg).is_ok());
    }
}
