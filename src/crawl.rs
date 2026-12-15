use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use regex::Regex;
use reqwest::StatusCode;
use reqwest::header::{
    AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue, LOCATION, PROXY_AUTHORIZATION,
    WWW_AUTHENTICATE,
};
use tokio::task::JoinSet;
use tokio::time::Instant;
use url::Url;

use crate::extract;
use crate::meta;
use crate::robots::Robots;
use crate::words::{self, WordOptions};

#[derive(Debug, Clone)]
pub struct Config {
    pub start: Url,
    pub depth: usize,
    pub offsite: bool,
    pub max_pages: Option<usize>,
    /// Paths not to follow, compared with a link's path and query, like
    /// CeWL's `--exclude`.
    pub exclude: HashSet<String>,
    /// Only follow links whose path matches, like CeWL's `--allowed`.
    pub allowed: Option<Regex>,
    pub concurrency: usize,
    pub delay: Duration,
    pub robots: bool,
    pub attrs: bool,
    pub words: WordOptions,
    /// Also count groups of this many words next to each other (0 = off).
    pub groups: usize,
    /// Read author names from linked PDF and Office documents, like CeWL's `-a`.
    pub meta: bool,
    pub user_agent: String,
    pub headers: Vec<String>,
    /// HTTP basic or digest auth, only sent to the start host.
    pub auth: Option<Auth>,
    pub proxy: Option<String>,
    /// Without `proxy`, use the proxy environment variables (HTTP_PROXY,
    /// HTTPS_PROXY, ALL_PROXY, NO_PROXY).
    pub env_proxy: bool,
    pub insecure: bool,
    pub timeout: Duration,
    pub verbose: bool,
    /// `-v` lines go to stdout, like CeWL's, unless this is set (for --json).
    pub verbose_to_stderr: bool,
}

impl Config {
    pub fn new(start: Url) -> Self {
        Self {
            start,
            depth: 2,
            offsite: false,
            max_pages: None,
            exclude: HashSet::new(),
            allowed: None,
            concurrency: 4,
            delay: Duration::ZERO,
            robots: true,
            attrs: false,
            words: WordOptions::default(),
            groups: 0,
            meta: false,
            user_agent: default_user_agent(),
            headers: Vec::new(),
            auth: None,
            proxy: None,
            env_proxy: true,
            insecure: false,
            timeout: Duration::from_secs(10),
            verbose: false,
            verbose_to_stderr: false,
        }
    }
}

impl Config {
    /// Prints a `-v` line. A failed write (e.g. a closed pipe) is ignored
    /// here; writing the words reports it.
    pub fn progress(&self, msg: std::fmt::Arguments) {
        if self.verbose_to_stderr {
            eprintln!("{msg}");
        } else {
            let _ = writeln!(std::io::stdout(), "{msg}");
        }
    }

    /// Says why a page was skipped: with -v, and always for the start page
    /// (on stderr, as the crawl ends there).
    fn skipped(&self, depth: usize, msg: std::fmt::Arguments) {
        if depth == 0 {
            eprintln!("{msg}");
        } else if self.verbose {
            self.progress(msg);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum AuthType {
    Basic,
    Digest,
}

/// Credentials for HTTP basic or digest auth (CeWL's `--auth_type`,
/// `--auth_user` and `--auth_pass`).
#[derive(Debug, Clone)]
pub struct Auth {
    pub kind: AuthType,
    pub user: String,
    pub pass: String,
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
    /// Word groups and their counts, with [`Config::groups`].
    pub groups: HashMap<String, usize>,
    pub emails: BTreeSet<String>,
    /// Names from document metadata, with [`Config::meta`].
    pub meta: BTreeSet<String>,
    pub pages: Vec<Url>,
    /// Documents read for metadata.
    pub documents: usize,
    /// The crawl was stopped early by [`crawl_until`]'s `stop` future.
    pub interrupted: bool,
}

/// Redirects followed for one link before giving up.
const MAX_REDIRECTS: usize = 10;
/// Redirects followed for robots.txt (RFC 9309 asks for at least five).
const MAX_ROBOTS_REDIRECTS: usize = 5;

/// Only this much of a page is read; the rest is ignored.
pub const MAX_PAGE_BYTES: usize = 10 * 1024 * 1024;
/// Only this much of robots.txt is read (RFC 9309 asks for at least 500 KiB).
const MAX_ROBOTS_BYTES: usize = 512 * 1024;

struct PageData {
    truncated: bool,
    body_hash: u64,
    words: Vec<String>,
    groups: Vec<String>,
    emails: Vec<String>,
    links: Vec<Url>,
}

enum Outcome {
    Page(PageData),
    Document { names: Vec<String>, truncated: bool },
    Redirect(Url),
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

/// Parses a "Name: value" header.
pub fn parse_header(h: &str) -> Result<(HeaderName, HeaderValue)> {
    let (name, value) = h
        .split_once(':')
        .with_context(|| format!("header {h:?} should look like \"Name: value\""))?;
    let name = HeaderName::from_bytes(name.trim().as_bytes())
        .with_context(|| format!("invalid header name in {h:?}"))?;
    let value = HeaderValue::from_str(value.trim())
        .with_context(|| format!("invalid header value in {h:?}"))?;
    Ok((name, value))
}

/// Headers that carry credentials. Like curl and browsers, these are only sent
/// to the start host, never to another host after a redirect or offsite link.
const CREDENTIAL_HEADERS: &[&str] = &["authorization", "cookie"];

fn is_credential(name: &HeaderName) -> bool {
    CREDENTIAL_HEADERS.contains(&name.as_str())
}

/// Proxy-Authorization from `-H` is only ever sent to the `--proxy`, also in
/// the CONNECT request that opens a tunnel for https, never to a site.
fn is_proxy_auth(name: &HeaderName) -> bool {
    name == PROXY_AUTHORIZATION
}

/// The client plus the -H credential headers and --auth-type credentials,
/// which are added per request only for the start host.
#[derive(Clone)]
struct Http {
    client: reqwest::Client,
    credentials: HeaderMap,
    auth: Option<Auth>,
    /// The last digest challenge from the start host. It's reused for later
    /// requests (with a higher nonce count) until the server sends a new one.
    digest: Arc<Mutex<Option<digest_auth::WwwAuthenticateHeader>>>,
    start_host: (String, Option<u16>),
}

impl Http {
    fn new(cfg: &Config) -> Result<Self> {
        let mut credentials = HeaderMap::new();
        for h in &cfg.headers {
            let (name, value) = parse_header(h)?;
            if cfg.auth.is_some() && name == AUTHORIZATION {
                bail!("use either an Authorization header or --auth-type, not both");
            }
            if is_credential(&name) {
                credentials.append(name, value);
            }
        }
        Ok(Self {
            client: build_client(cfg)?,
            credentials,
            auth: cfg.auth.clone(),
            digest: Arc::default(),
            start_host: (host_key(&cfg.start), cfg.start.port_or_known_default()),
        })
    }

    fn is_start_host(&self, url: &Url) -> bool {
        (host_key(url), url.port_or_known_default()) == self.start_host
    }

    fn get(&self, url: &Url) -> reqwest::RequestBuilder {
        let req = self.client.get(url.clone());
        if !self.is_start_host(url) {
            return req;
        }
        let req = req.headers(self.credentials.clone());
        match &self.auth {
            Some(a) if a.kind == AuthType::Basic => req.basic_auth(&a.user, Some(&a.pass)),
            Some(a) => match self.digest_header(url, a) {
                Some(value) => req.header(AUTHORIZATION, value),
                None => req,
            },
            None => req,
        }
    }

    /// The Authorization value for `url` from the saved digest challenge.
    fn digest_header(&self, url: &Url, auth: &Auth) -> Option<String> {
        let mut challenge = self.digest.lock().unwrap();
        let ctx =
            digest_auth::AuthContext::new(auth.user.as_str(), auth.pass.as_str(), robots_path(url));
        Some(challenge.as_mut()?.respond(&ctx).ok()?.to_header_string())
    }

    /// Sends a GET. With digest auth, a 401 with a new challenge from the
    /// start host is answered once; a second 401 is returned as it is.
    async fn send(&self, url: &Url) -> reqwest::Result<reqwest::Response> {
        let resp = self.get(url).send().await?;
        if resp.status() == StatusCode::UNAUTHORIZED
            && self.is_start_host(url)
            && self
                .auth
                .as_ref()
                .is_some_and(|a| a.kind == AuthType::Digest)
            && let Some(challenge) = digest_challenge(&resp)
        {
            *self.digest.lock().unwrap() = Some(challenge);
            return self.get(url).send().await;
        }
        Ok(resp)
    }
}

/// The digest challenge in a response's WWW-Authenticate headers, if any.
fn digest_challenge(resp: &reqwest::Response) -> Option<digest_auth::WwwAuthenticateHeader> {
    resp.headers()
        .get_all(WWW_AUTHENTICATE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .filter_map(|v| {
            // the scheme name is case-insensitive
            let v = v.trim_start();
            v.get(..7)
                .is_some_and(|s| s.eq_ignore_ascii_case("digest "))
                .then(|| &v[7..])
        })
        .find_map(|params| digest_auth::parse(params).ok())
}

/// Builds the HTTP client. Credential headers from `-H` are left out; see
/// [`CREDENTIAL_HEADERS`].
pub fn build_client(cfg: &Config) -> Result<reqwest::Client> {
    // ring builds fast and links statically on musl. It lacks post-quantum key
    // exchange, which doesn't matter for this tool. Errors only if a provider
    // is already installed.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();

    let mut headers = HeaderMap::new();
    let mut proxy_auth = None;
    for h in &cfg.headers {
        let (name, value) = parse_header(h)?;
        if is_proxy_auth(&name) {
            proxy_auth = Some(value);
        } else if !is_credential(&name) {
            headers.append(name, value);
        }
    }

    let mut builder = reqwest::Client::builder()
        .user_agent(&cfg.user_agent)
        .default_headers(headers)
        .timeout(cfg.timeout)
        // Redirects are followed by the crawler so they get the same offsite
        // and robots.txt checks as links.
        .redirect(reqwest::redirect::Policy::none())
        .tls_danger_accept_invalid_certs(cfg.insecure);
    match (&cfg.proxy, proxy_auth) {
        (Some(p), auth) => {
            let mut proxy = reqwest::Proxy::all(p).context("invalid proxy URL")?;
            if let Some(auth) = auth {
                proxy = proxy.custom_http_auth(auth);
            }
            builder = builder.proxy(proxy);
        }
        (None, Some(_)) => {
            eprintln!("warning: Proxy-Authorization is only sent to a --proxy, ignoring it");
        }
        (None, None) => {}
    }
    if cfg.proxy.is_none() && !cfg.env_proxy {
        builder = builder.no_proxy();
    }
    Ok(builder.build()?)
}

/// Shows a URL with its password, if it has one, replaced by `***`, so
/// credentials given in the start URL are never printed.
pub struct Shown<'a>(pub &'a Url);

impl std::fmt::Display for Shown<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        if self.0.password().is_none() {
            return self.0.fmt(f);
        }
        let mut url = self.0.clone();
        let _ = url.set_password(Some("***"));
        url.fmt(f)
    }
}

fn host_key(url: &Url) -> String {
    url.host_str().unwrap_or_default().to_ascii_lowercase()
}

fn origin_key(url: &Url) -> String {
    url.origin().ascii_serialization()
}

/// Reads up to `limit` bytes of the body. Returns the bytes and whether the
/// body was longer than that.
async fn read_limited(
    mut resp: reqwest::Response,
    limit: usize,
) -> reqwest::Result<(Vec<u8>, bool)> {
    let mut body = Vec::new();
    while let Some(chunk) = resp.chunk().await? {
        let room = limit - body.len();
        if chunk.len() > room {
            body.extend_from_slice(&chunk[..room]);
            return Ok((body, true));
        }
        body.extend_from_slice(&chunk);
    }
    Ok((body, false))
}

/// Where a 3xx response points to, if it's an http(s) URL.
fn redirect_target(resp: &reqwest::Response) -> Option<Url> {
    if !resp.status().is_redirection() {
        return None;
    }
    let location = resp.headers().get(LOCATION)?.to_str().ok()?;
    let mut url = resp.url().join(location.trim()).ok()?;
    url.set_fragment(None);
    matches!(url.scheme(), "http" | "https").then_some(url)
}

/// Why a URL is skipped by `--exclude` or `--allowed`, if it is. Like CeWL,
/// this applies to the start URL as well as to links and redirects.
fn filtered(cfg: &Config, url: &Url) -> Option<&'static str> {
    if cfg.exclude.contains(&robots_path(url)) {
        return Some("excluded by --exclude");
    }
    if cfg
        .allowed
        .as_ref()
        .is_some_and(|re| !re.is_match(url.path()))
    {
        return Some("path doesn't match --allowed");
    }
    None
}

fn robots_path(url: &Url) -> String {
    match url.query() {
        Some(q) => format!("{}?{q}", url.path()),
        None => url.path().to_string(),
    }
}

async fn fetch_robots(http: &Http, throttle: &Throttle, url: &Url, user_agent: &str) -> Robots {
    let Ok(mut robots_url) = url.join("/robots.txt") else {
        return Robots::allow_all();
    };
    let mut redirects = 0;
    loop {
        throttle.wait().await;
        let resp = http.send(&robots_url).await;
        if let Ok(r) = &resp
            && r.status().is_redirection()
        {
            // Followed even to another host (RFC 9309, 2.3.1.2); credential
            // headers still only go to the start host. Too many redirects or
            // no usable Location counts as no robots.txt.
            match redirect_target(r) {
                Some(next) if redirects < MAX_ROBOTS_REDIRECTS => {
                    redirects += 1;
                    robots_url = next;
                    continue;
                }
                _ => return Robots::allow_all(),
            }
        }
        return robots_from_response(resp, &robots_url, user_agent).await;
    }
}

async fn robots_from_response(
    resp: reqwest::Result<reqwest::Response>,
    robots_url: &Url,
    user_agent: &str,
) -> Robots {
    // A body cut off by a network error counts as a failed request.
    let resp = match resp {
        Ok(resp) if resp.status().is_success() => {
            match read_limited(resp, MAX_ROBOTS_BYTES).await {
                Ok((body, _)) => {
                    return Robots::parse(&String::from_utf8_lossy(&body), user_agent);
                }
                Err(e) => Err(e),
            }
        }
        other => other,
    };
    match resp {
        Ok(resp) if resp.status().is_server_error() => {
            eprintln!(
                "warning: {robots_url} returned {}, treating site as disallowed",
                resp.status(),
                robots_url = Shown(robots_url)
            );
            Robots::disallow_all()
        }
        Ok(_) => Robots::allow_all(),
        Err(e) => {
            let e = anyhow::Error::from(e);
            eprintln!(
                "warning: could not fetch {robots_url}, treating site as disallowed: {e:#}",
                robots_url = Shown(robots_url)
            );
            Robots::disallow_all()
        }
    }
}

async fn fetch_page(
    http: Http,
    throttle: Arc<Throttle>,
    url: Url,
    attrs: bool,
    opts: WordOptions,
    groups: usize,
    meta: bool,
) -> Result<Outcome> {
    throttle.wait().await;
    let resp = http.send(&url).await?;
    let status = resp.status();
    if status.is_redirection() {
        return Ok(match redirect_target(&resp) {
            Some(target) => Outcome::Redirect(target),
            None => Outcome::Skipped(format!("status {status} without a usable Location")),
        });
    }
    // Like CeWL, the text of an error page (a custom 404, say) is read too,
    // as it can leak words. Only a 401 is skipped, as in CeWL.
    if status == StatusCode::UNAUTHORIZED {
        return Ok(Outcome::Skipped(format!("status {status}")));
    }
    let content_type = resp
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("text/html")
        .to_ascii_lowercase();
    // A document is decided by its extension first, as in CeWL, so a PDF
    // sent as application/octet-stream is still read.
    if meta && meta::is_document(&url, &content_type) {
        if !status.is_success() {
            return Ok(Outcome::Skipped(format!("status {status}")));
        }
        let (bytes, truncated) = read_limited(resp, meta::MAX_DOC_BYTES).await?;
        let names = tokio::task::spawn_blocking(move || meta::extract(&bytes))
            .await
            .context("reading document metadata failed")?;
        return Ok(Outcome::Document { names, truncated });
    }
    if !status.is_success() && !content_type.contains("html") {
        return Ok(Outcome::Skipped(format!("status {status}")));
    }
    if !content_type.contains("html") {
        return Ok(Outcome::Skipped(format!("content type {content_type}")));
    }
    let (bytes, truncated) = read_limited(resp, MAX_PAGE_BYTES).await?;
    let body = extract::decode_html(&bytes, &content_type);
    let mut hasher = DefaultHasher::new();
    body.hash(&mut hasher);
    let body_hash = hasher.finish();

    let page = extract::parse_html(&body, &url, attrs);
    let words = page
        .text
        .iter()
        .flat_map(|t| words::tokenize(t, &opts))
        .collect();
    let groups = words::groups(&page.text, groups, &opts);
    Ok(Outcome::Page(PageData {
        truncated,
        body_hash,
        words,
        groups,
        emails: page.emails,
        links: page.links,
    }))
}

/// Crawls breadth-first from the start URL and counts words across all pages.
pub async fn crawl(cfg: &Config) -> Result<CrawlResult> {
    crawl_until(cfg, std::future::pending()).await
}

/// Like [`crawl`], but stops as soon as `stop` completes (e.g. on Ctrl-C)
/// and returns what was found until then, with `interrupted` set.
pub async fn crawl_until(cfg: &Config, stop: impl Future<Output = ()>) -> Result<CrawlResult> {
    let mut result = CrawlResult::default();
    // Pages are added to `result` between awaits, so dropping the crawl at
    // any await leaves only whole pages in it. Dropping it also aborts the
    // requests still running.
    tokio::select! {
        r = crawl_into(cfg, &mut result) => r?,
        () = stop => result.interrupted = true,
    }
    Ok(result)
}

async fn crawl_into(cfg: &Config, result: &mut CrawlResult) -> Result<()> {
    if !matches!(cfg.start.scheme(), "http" | "https") {
        bail!("only http and https URLs are supported");
    }
    let http = Http::new(cfg)?;
    let throttle = Arc::new(Throttle {
        delay: cfg.delay,
        next: Mutex::new(Instant::now()),
    });
    let concurrency = cfg.concurrency.max(1);

    // Links are compared without their fragment, so the start URL is too.
    let mut start = cfg.start.clone();
    start.set_fragment(None);
    if let Some(why) = filtered(cfg, &start) {
        // Nothing is fetched, so always say why.
        eprintln!("skipped {start}: {why}", start = Shown(&start));
        return Ok(());
    }
    // The sites (scheme, host and port) that aren't offsite. As in CeWL, a
    // link to another port or scheme on the same host is offsite.
    let mut sites: HashSet<String> = HashSet::from([origin_key(&start)]);
    let mut seen: HashSet<String> = HashSet::from([start.to_string()]);
    // (url, depth, redirects followed to get here)
    let mut queue: VecDeque<(Url, usize, usize)> = VecDeque::from([(start, 0, 0)]);
    let mut robots: HashMap<String, Robots> = HashMap::new();
    let mut inflight = JoinSet::new();
    let mut started = 0usize;
    let mut bodies: HashSet<u64> = HashSet::new();
    // Offsite links already reported by -v.
    let mut offsite_seen: HashSet<String> = HashSet::new();

    // The depth of the pages being fetched. A page is only started once all
    // pages less deep are done, so every link gets the depth of the
    // shallowest page it's on, and of two pages with the same content the
    // one whose links are followed is the shallower, however long each takes.
    let mut level = 0usize;

    loop {
        while inflight.len() < concurrency && cfg.max_pages.is_none_or(|m| started < m) {
            if queue
                .front()
                .is_some_and(|&(_, depth, _)| !inflight.is_empty() && depth > level)
            {
                break;
            }
            let Some((url, depth, hops)) = queue.pop_front() else {
                break;
            };
            if cfg.robots {
                let key = origin_key(&url);
                if !robots.contains_key(&key) {
                    let r = fetch_robots(&http, &throttle, &url, &cfg.user_agent).await;
                    robots.insert(key.clone(), r);
                }
                if !robots[&key].allowed(&robots_path(&url)) {
                    // Always say why the start page was skipped.
                    cfg.skipped(
                        depth,
                        format_args!("robots.txt disallows {url}", url = Shown(&url)),
                    );
                    continue;
                }
            }
            if cfg.verbose {
                cfg.progress(format_args!(
                    "fetching {url} (depth {depth})",
                    url = Shown(&url)
                ));
            }
            started += 1;
            level = depth;
            let task = fetch_page(
                http.clone(),
                throttle.clone(),
                url.clone(),
                cfg.attrs,
                cfg.words.clone(),
                cfg.groups,
                cfg.meta,
            );
            inflight.spawn(async move { (url, depth, hops, task.await) });
        }

        let Some(joined) = inflight.join_next().await else {
            break;
        };
        let (url, depth, hops, outcome) = joined.context("crawl task failed")?;
        let page = match outcome {
            Ok(Outcome::Page(p)) => p,
            Ok(Outcome::Redirect(target)) => {
                // A redirect isn't a page, so it doesn't count towards --max-pages.
                started -= 1;
                if hops >= MAX_REDIRECTS {
                    eprintln!("error: {url}: too many redirects", url = Shown(&url));
                    continue;
                }
                // Follow a redirect on the start page (e.g. to www. or https)
                // without treating it as offsite.
                if depth == 0 {
                    sites.insert(origin_key(&target));
                } else if !cfg.offsite && !sites.contains(&origin_key(&target)) {
                    if cfg.verbose {
                        cfg.progress(format_args!(
                            "skipped {url}: redirected offsite to {target}",
                            url = Shown(&url),
                            target = Shown(&target)
                        ));
                    }
                    continue;
                }
                // Also for the start page, as the filters apply to it too.
                if let Some(why) = filtered(cfg, &target) {
                    cfg.skipped(
                        depth,
                        format_args!(
                            "skipped {url}: redirected to {target}, {why}",
                            url = Shown(&url),
                            target = Shown(&target)
                        ),
                    );
                    continue;
                }
                if seen.insert(target.to_string()) {
                    if cfg.verbose {
                        cfg.progress(format_args!(
                            "{url} redirected to {target}",
                            url = Shown(&url),
                            target = Shown(&target)
                        ));
                    }
                    queue.push_front((target, depth, hops + 1));
                } else {
                    cfg.skipped(
                        depth,
                        format_args!(
                            "skipped {url}: redirected to {target}, already seen",
                            url = Shown(&url),
                            target = Shown(&target)
                        ),
                    );
                }
                continue;
            }
            Ok(Outcome::Document { names, truncated }) => {
                if cfg.verbose {
                    if truncated {
                        cfg.progress(format_args!(
                            "{url}: only read the first {} bytes",
                            meta::MAX_DOC_BYTES,
                            url = Shown(&url)
                        ));
                    }
                    cfg.progress(format_args!(
                        "{url}: {} names in the metadata",
                        names.len(),
                        url = Shown(&url)
                    ));
                }
                result.documents += 1;
                result.meta.extend(names);
                continue;
            }
            Ok(Outcome::Skipped(why)) => {
                cfg.skipped(
                    depth,
                    format_args!("skipped {url}: {why}", url = Shown(&url)),
                );
                continue;
            }
            Err(e) => {
                // {:#} includes the cause, e.g. "Connection refused".
                eprintln!("error: {url}: {e:#}", url = Shown(&url));
                continue;
            }
        };

        if page.truncated && cfg.verbose {
            cfg.progress(format_args!(
                "{url}: only read the first {MAX_PAGE_BYTES} bytes",
                url = Shown(&url)
            ));
        }
        // The same page under two URLs (e.g. / and /index.html) is only counted once.
        if !bodies.insert(page.body_hash) {
            if cfg.verbose {
                cfg.progress(format_args!(
                    "skipped {url}: same content as an earlier page",
                    url = Shown(&url)
                ));
            }
            continue;
        }

        for w in page.words {
            *result.words.entry(w).or_default() += 1;
        }
        for g in page.groups {
            *result.groups.entry(g).or_default() += 1;
        }
        result.emails.extend(page.emails);
        result.pages.push(url);

        if depth < cfg.depth {
            for link in page.links {
                if !cfg.offsite && !sites.contains(&origin_key(&link)) {
                    if cfg.verbose && offsite_seen.insert(link.to_string()) {
                        cfg.progress(format_args!(
                            "skipped {link}: offsite link",
                            link = Shown(&link)
                        ));
                    }
                    continue;
                }
                if seen.insert(link.to_string()) {
                    if let Some(why) = filtered(cfg, &link) {
                        if cfg.verbose {
                            cfg.progress(format_args!(
                                "skipped {link}: {why}",
                                link = Shown(&link)
                            ));
                        }
                        continue;
                    }
                    queue.push_back((link, depth + 1, 0));
                }
            }
        }
    }

    Ok(())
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
    fn exclude_and_allowed() {
        let mut cfg = Config::new(Url::parse("http://x.test/").unwrap());
        let url = |s: &str| Url::parse(&format!("http://x.test{s}")).unwrap();
        assert_eq!(filtered(&cfg, &url("/any")), None);

        // --exclude matches the path and query exactly
        cfg.exclude = HashSet::from(["/logout".to_string(), "/search?q=1".to_string()]);
        assert!(filtered(&cfg, &url("/logout")).is_some());
        assert!(filtered(&cfg, &url("/search?q=1")).is_some());
        assert_eq!(filtered(&cfg, &url("/search?q=2")), None);
        assert_eq!(filtered(&cfg, &url("/logout/now")), None);

        // --allowed is a regex searched for in the path, without the query
        cfg.allowed = Some(Regex::new("^/blog/").unwrap());
        assert_eq!(filtered(&cfg, &url("/blog/post?id=1")), None);
        assert_eq!(
            filtered(&cfg, &url("/about?x=/blog/")),
            Some("path doesn't match --allowed")
        );
        cfg.allowed = Some(Regex::new("post").unwrap());
        assert_eq!(filtered(&cfg, &url("/blog/post")), None);
    }

    #[test]
    fn shown_masks_the_password() {
        let url = Url::parse("http://bob:p%40ss@x.test:8080/a?b=1").unwrap();
        assert_eq!(Shown(&url).to_string(), "http://bob:***@x.test:8080/a?b=1");
        let url = Url::parse("http://bob@x.test/").unwrap();
        assert_eq!(Shown(&url).to_string(), "http://bob@x.test/");
        let url = Url::parse("https://x.test/").unwrap();
        assert_eq!(Shown(&url).to_string(), "https://x.test/");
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

    #[test]
    fn parse_header_errors_name_the_problem() {
        let err = |h: &str| format!("{:#}", parse_header(h).unwrap_err());
        assert!(err("NoColon").contains("should look like"));
        assert!(err("Bad Name: x").contains("invalid header name"));
        assert!(err("X-Test: a\u{1}b").contains("invalid header value"));
        let (name, value) = parse_header("  X-Test :  spaced  ").unwrap();
        assert_eq!(
            (name.as_str(), value.to_str().unwrap()),
            ("x-test", "spaced")
        );
        // the value may itself contain colons
        assert_eq!(parse_header("Referer: http://a/").unwrap().1, "http://a/");
    }

    #[tokio::test]
    async fn bad_config_is_an_error_before_any_request() {
        let start = Url::parse("http://127.0.0.1:9/").unwrap();
        let mut cfg = Config::new(start.clone());
        cfg.proxy = Some("::bad".into());
        let err = crawl(&cfg).await.unwrap_err();
        assert!(format!("{err:#}").contains("invalid proxy URL"), "{err:#}");
        let mut cfg = Config::new(start);
        cfg.headers = vec!["X-Test: a\nb".into()];
        let err = crawl(&cfg).await.unwrap_err();
        assert!(
            format!("{err:#}").contains("invalid header value"),
            "{err:#}"
        );
    }
}
