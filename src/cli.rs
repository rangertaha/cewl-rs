use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result};
use clap::Parser;
use clap::error::ErrorKind;
use url::Url;

use crate::crawl::{Auth, AuthType, Config, default_user_agent, parse_header};
use crate::words::WordOptions;

/// Crawl a website and build a wordlist from its text.
#[derive(Debug, Parser)]
#[command(
    name = "cewl-rs",
    version,
    after_help = "Exit status: 0 on success, 1 on errors (including when no page could be fetched), 2 on usage errors.\nCtrl-C or SIGTERM stops the crawl and writes the words found so far (exit status 130 or 143).\nOnly crawl sites you are allowed to."
)]
pub struct Args {
    /// URL to start crawling from (http:// is added if it has no scheme)
    #[arg(required_unless_present_any = ["completions", "man"], value_parser = parse_url)]
    pub url: Option<Url>,

    /// How many links deep to follow from the start page
    #[arg(short, long, default_value_t = 2)]
    pub depth: usize,

    /// Follow links to other sites (another host, port or scheme)
    #[arg(short = 'o', long)]
    pub offsite: bool,

    /// Minimum word length
    #[arg(
        short = 'm',
        long = "min-length",
        visible_alias = "min_word_length",
        default_value_t = 3
    )]
    pub min_length: usize,

    /// Maximum word length
    #[arg(short = 'x', long = "max-length", visible_alias = "max_word_length")]
    pub max_length: Option<usize>,

    /// Show the count for each word
    #[arg(short, long)]
    pub count: bool,

    /// Don't output the wordlist (e.g. to only collect emails with -e)
    #[arg(short = 'n', long = "no-words")]
    pub no_words: bool,

    /// Lowercase all words
    #[arg(long)]
    pub lowercase: bool,

    /// Keep words that contain digits
    #[arg(long)]
    pub with_numbers: bool,

    /// Convert ä, ö, ü and ß to ae, oe, ue and ss
    #[arg(long)]
    pub convert_umlauts: bool,

    /// Also list groups of N words that appear next to each other
    #[arg(short = 'g', long, value_name = "N", value_parser = at_least_one::<usize>)]
    pub groups: Option<usize>,

    /// Also read alt and title attributes and meta description/keywords
    #[arg(long)]
    pub attrs: bool,

    /// Extract email addresses
    #[arg(short, long)]
    pub email: bool,

    /// Write email addresses to this file instead of stdout (implies -e)
    #[arg(long, visible_alias = "email_file", value_name = "FILE")]
    pub email_file: Option<PathBuf>,

    /// Read author names from the metadata of linked PDF and Office documents
    #[arg(short = 'a', long)]
    pub meta: bool,

    /// Write the document metadata to this file instead of stdout (implies -a)
    #[arg(long = "meta-file", visible_alias = "meta_file", value_name = "FILE")]
    pub meta_file: Option<PathBuf>,

    /// Accepted for CeWL's --meta-temp-dir and ignored, documents are read in memory
    #[arg(long = "meta-temp-dir", value_name = "DIR", hide = true)]
    pub meta_temp_dir: Option<PathBuf>,

    /// Write the wordlist to this file
    #[arg(
        short = 'w',
        long = "write",
        visible_alias = "output",
        value_name = "FILE"
    )]
    pub output: Option<PathBuf>,

    /// Write words, counts and emails as JSON
    #[arg(long)]
    pub json: bool,

    /// User agent to send
    #[arg(short = 'u', long, visible_alias = "ua", default_value_t = default_user_agent(), value_parser = check_user_agent)]
    pub user_agent: String,

    /// Extra request header, e.g. "Cookie: a=b" (can be repeated).
    /// Authorization and Cookie are only sent to the start host, Proxy-Authorization
    /// only to --proxy
    #[arg(short = 'H', long = "header", value_name = "HEADER", value_parser = check_header)]
    pub headers: Vec<String>,

    /// HTTP auth to use with --auth-user and --auth-pass, only sent to the start host
    #[arg(
        long = "auth-type",
        visible_alias = "auth_type",
        value_enum,
        ignore_case = true,
        requires_all = ["auth_user", "auth_pass"]
    )]
    pub auth_type: Option<AuthType>,

    /// Username for --auth-type
    #[arg(
        long = "auth-user",
        visible_alias = "auth_user",
        value_name = "USER",
        requires = "auth_type"
    )]
    pub auth_user: Option<String>,

    /// Password for --auth-type
    #[arg(
        long = "auth-pass",
        visible_alias = "auth_pass",
        value_name = "PASS",
        requires = "auth_type"
    )]
    pub auth_pass: Option<String>,

    /// HTTP or HTTPS proxy URL, e.g. http://127.0.0.1:8080. Without it the
    /// HTTP_PROXY, HTTPS_PROXY, ALL_PROXY and NO_PROXY variables are used
    #[arg(long, value_parser = check_proxy, conflicts_with = "proxy_host")]
    pub proxy: Option<String>,

    /// HTTP proxy host, the same as --proxy http://HOST:PORT
    #[arg(long, visible_alias = "proxy_host", value_name = "HOST", value_parser = check_proxy_host)]
    pub proxy_host: Option<String>,

    /// Port for --proxy-host
    #[arg(
        long,
        visible_alias = "proxy_port",
        value_name = "PORT",
        default_value_t = 8080,
        requires = "proxy_host"
    )]
    pub proxy_port: u16,

    /// User name for --proxy-host
    #[arg(
        long,
        visible_alias = "proxy_username",
        value_name = "USER",
        requires = "proxy_host"
    )]
    pub proxy_username: Option<String>,

    /// Password for --proxy-username
    #[arg(
        long,
        visible_alias = "proxy_password",
        value_name = "PASS",
        requires = "proxy_username"
    )]
    pub proxy_password: Option<String>,

    /// Don't verify TLS certificates
    #[arg(long)]
    pub insecure: bool,

    /// Accepted for CeWL's -k/--keep and ignored (CeWL keeps the documents
    /// it downloads for -a; cewl-rs reads them in memory)
    #[arg(short = 'k', long)]
    pub keep: bool,

    /// Number of requests to run at once
    #[arg(short = 't', long, default_value_t = 4, value_parser = at_least_one::<usize>)]
    pub concurrency: usize,

    /// Delay between requests in milliseconds
    #[arg(long, value_name = "MS", default_value_t = 0)]
    pub delay: u64,

    /// Request timeout in seconds
    #[arg(long, value_name = "SECS", default_value_t = 10, value_parser = at_least_one::<u64>)]
    pub timeout: u64,

    /// Stop after fetching this many pages
    #[arg(long, value_parser = at_least_one::<usize>)]
    pub max_pages: Option<usize>,

    /// File of paths not to follow, one per line, e.g. /logout or /search?q=1
    #[arg(long, value_name = "FILE")]
    pub exclude: Option<PathBuf>,

    /// Only follow links whose path matches this regex, e.g. "^/blog/"
    #[arg(long, value_name = "REGEX", value_parser = parse_regex)]
    pub allowed: Option<regex::Regex>,

    /// Don't fetch or follow robots.txt
    #[arg(long)]
    pub ignore_robots: bool,

    /// Print progress to stdout, like CeWL (to stderr with --json)
    #[arg(short, long, visible_alias = "debug")]
    pub verbose: bool,

    /// Print shell completions for SHELL and exit
    #[arg(long, value_name = "SHELL", exclusive = true)]
    pub completions: Option<clap_complete::Shell>,

    /// Print the man page and exit
    #[arg(long, exclusive = true)]
    pub man: bool,

    // CeWL options that cewl-rs doesn't support. They are parsed so that
    // using one gives an error that names it; see `Args::unsupported`.
    #[arg(long = "keep-js", hide = true)]
    keep_js: bool,
    #[arg(long = "keep-css", hide = true)]
    keep_css: bool,
    #[arg(long = "capture-paths", hide = true)]
    capture_paths: bool,
    #[arg(long = "capture-subdomains", hide = true)]
    capture_subdomains: bool,
    #[arg(long = "capture-domain", hide = true)]
    capture_domain: bool,
    #[arg(long = "capture-url-structure", hide = true)]
    capture_url_structure: bool,
}

fn parse_url(s: &str) -> Result<Url, String> {
    // Like CeWL, "example.test/path" means http://example.test/path.
    let url = if s.contains("://") {
        Url::parse(s)
    } else {
        Url::parse(&format!("http://{s}"))
    };
    let url = url.map_err(|e| e.to_string())?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("only http and https URLs are supported".into());
    }
    Ok(url)
}

fn at_least_one<T>(s: &str) -> Result<T, String>
where
    T: std::str::FromStr<Err = std::num::ParseIntError> + PartialEq + From<u8>,
{
    match s.parse::<T>() {
        Ok(n) if n == T::from(0) => Err("must be at least 1".into()),
        Ok(n) => Ok(n),
        Err(e) => Err(e.to_string()),
    }
}

fn parse_regex(s: &str) -> Result<regex::Regex, String> {
    regex::Regex::new(s).map_err(|e| e.to_string())
}

/// Reads an --exclude file: one path per line, blank lines skipped.
fn read_exclude(path: &std::path::Path) -> Result<std::collections::HashSet<String>> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("can't read exclude file {}", path.display()))?;
    Ok(text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect())
}

fn check_user_agent(s: &str) -> Result<String, String> {
    reqwest::header::HeaderValue::from_str(s)
        .map_err(|_| "not a valid header value".to_string())?;
    Ok(s.to_string())
}

fn check_header(s: &str) -> Result<String, String> {
    parse_header(s).map_err(|e| format!("{e:#}"))?;
    Ok(s.to_string())
}

fn check_proxy(s: &str) -> Result<String, String> {
    // Without a scheme reqwest assumes http://. SOCKS support isn't built in.
    if let Some((scheme, _)) = s.split_once("://")
        && !scheme.eq_ignore_ascii_case("http")
        && !scheme.eq_ignore_ascii_case("https")
    {
        return Err("only http and https proxies are supported".into());
    }
    reqwest::Proxy::all(s).map_err(|_| "not a valid proxy URL".to_string())?;
    Ok(s.to_string())
}

fn check_proxy_host(s: &str) -> Result<String, String> {
    proxy_host_url(s, 8080)?;
    Ok(s.to_string())
}

/// The http:// proxy URL for a --proxy-host and port, if the host is only a
/// host name or address.
fn proxy_host_url(host: &str, port: u16) -> Result<Url, String> {
    // An IPv6 address needs brackets in a URL.
    let host_part = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_string()
    };
    Url::parse(&format!("http://{host_part}:{port}"))
        .ok()
        .filter(|u| {
            u.host_str().is_some_and(|h| !h.is_empty())
                && u.path() == "/"
                && u.username().is_empty()
                && u.password().is_none()
                && u.query().is_none()
                && u.fragment().is_none()
        })
        .ok_or_else(|| format!("--proxy-host {host:?} is not a host name or address"))
}

impl Args {
    /// Parses the command line like [`Parser::parse`], and exits with a usage
    /// error if a CeWL option that isn't supported was given, or options that
    /// can't be used together.
    pub fn parse_checked() -> Self {
        let args = Self::parse();
        if let Some(msg) = args.unsupported().or_else(|| args.conflict()) {
            <Self as clap::CommandFactory>::command()
                .error(ErrorKind::ArgumentConflict, msg)
                .exit();
        }
        args
    }

    /// Says which CeWL option that isn't supported was given, if any.
    pub fn unsupported(&self) -> Option<String> {
        let what = if self.keep_js {
            "--keep-js (words from scripts)"
        } else if self.keep_css {
            "--keep-css (words from stylesheets)"
        } else if self.capture_paths {
            "--capture-paths (words from URL paths)"
        } else if self.capture_subdomains {
            "--capture-subdomains (words from subdomains)"
        } else if self.capture_domain {
            "--capture-domain (the domain as a word)"
        } else if self.capture_url_structure {
            "--capture-url-structure (words from URLs)"
        } else {
            return None;
        };
        Some(format!(
            "the CeWL option {what} is not supported by cewl-rs"
        ))
    }

    /// Says which options given can't be used together, if any.
    pub fn conflict(&self) -> Option<String> {
        let auth_header = self
            .headers
            .iter()
            .any(|h| parse_header(h).is_ok_and(|(name, _)| name == reqwest::header::AUTHORIZATION));
        (self.auth_type.is_some() && auth_header)
            .then(|| "use either an Authorization header or --auth-type, not both".to_string())
    }

    /// The proxy URL from --proxy, or from --proxy-host and its companions.
    fn proxy_url(&self) -> Result<Option<String>> {
        let Some(host) = &self.proxy_host else {
            return Ok(self.proxy.clone());
        };
        let mut url = proxy_host_url(host, self.proxy_port).map_err(anyhow::Error::msg)?;
        if let Some(user) = &self.proxy_username {
            // These percent-encode the values; they can't fail for an http URL.
            let _ = url.set_username(user);
            let _ = url.set_password(self.proxy_password.as_deref());
        }
        Ok(Some(url.to_string()))
    }

    pub fn to_config(&self) -> Result<Config> {
        let start = self.url.clone().context("missing URL")?;
        let mut cfg = Config::new(start);
        cfg.depth = self.depth;
        cfg.offsite = self.offsite;
        cfg.max_pages = self.max_pages;
        if let Some(path) = &self.exclude {
            cfg.exclude = read_exclude(path)?;
        }
        cfg.allowed = self.allowed.clone();
        cfg.concurrency = self.concurrency;
        cfg.delay = Duration::from_millis(self.delay);
        cfg.robots = !self.ignore_robots;
        cfg.attrs = self.attrs;
        cfg.words = WordOptions {
            min_len: self.min_length,
            max_len: self.max_length,
            lowercase: self.lowercase,
            with_numbers: self.with_numbers,
            convert_umlauts: self.convert_umlauts,
        };
        cfg.groups = self.groups.unwrap_or(0);
        cfg.meta = self.meta || self.meta_file.is_some();
        cfg.user_agent = self.user_agent.clone();
        cfg.headers = self.headers.clone();
        if let (Some(kind), Some(user), Some(pass)) =
            (self.auth_type, &self.auth_user, &self.auth_pass)
        {
            cfg.auth = Some(Auth {
                kind,
                user: user.clone(),
                pass: pass.clone(),
            });
        }
        cfg.proxy = self.proxy_url()?;
        cfg.insecure = self.insecure;
        cfg.timeout = Duration::from_secs(self.timeout);
        cfg.verbose = self.verbose;
        // Progress goes to stdout like CeWL's, unless stdout carries JSON.
        cfg.verbose_to_stderr = self.json;
        Ok(cfg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_flags() {
        let args = Args::try_parse_from([
            "cewl-rs",
            "http://127.0.0.1:8000/",
            "-d",
            "1",
            "-m",
            "5",
            "-x",
            "9",
            "-c",
            "--lowercase",
            "-H",
            "X-A: 1",
            "-H",
            "X-B: 2",
            "--insecure",
            "--ignore-robots",
            "--max-pages",
            "3",
            "--delay",
            "250",
            "--convert-umlauts",
        ])
        .unwrap();
        let cfg = args.to_config().unwrap();
        assert!(cfg.words.convert_umlauts);
        assert_eq!(cfg.depth, 1);
        assert_eq!(cfg.words.min_len, 5);
        assert_eq!(cfg.words.max_len, Some(9));
        assert!(cfg.words.lowercase && args.count && cfg.insecure && !cfg.robots);
        assert_eq!(cfg.headers, ["X-A: 1", "X-B: 2"]);
        assert_eq!(cfg.max_pages, Some(3));
        assert_eq!(cfg.delay, Duration::from_millis(250));
    }

    #[test]
    fn cewl_option_spellings() {
        let args = Args::try_parse_from([
            "cewl-rs",
            "-o",
            "-w",
            "words.txt",
            "--ua",
            "supercow",
            "--min_word_length",
            "4",
            "--max_word_length",
            "8",
            "--email_file",
            "emails.txt",
            "--debug",
            "http://127.0.0.1/",
        ])
        .unwrap();
        assert!(args.offsite && args.verbose);
        assert_eq!(args.output, Some(PathBuf::from("words.txt")));
        assert_eq!(args.email_file, Some(PathBuf::from("emails.txt")));
        let cfg = args.to_config().unwrap();
        assert!(cfg.offsite && cfg.verbose);
        assert_eq!(cfg.user_agent, "supercow");
        assert_eq!((cfg.words.min_len, cfg.words.max_len), (4, Some(8)));

        // the long names of the other spellings
        let args = Args::try_parse_from([
            "cewl-rs",
            "--offsite",
            "--write",
            "a.txt",
            "-u",
            "x",
            "http://127.0.0.1/",
        ])
        .unwrap();
        assert!(args.offsite);
        assert_eq!(args.output, Some(PathBuf::from("a.txt")));
        let args = Args::try_parse_from(["cewl-rs", "--output", "b.txt", "http://127.0.0.1/"]);
        assert_eq!(args.unwrap().output, Some(PathBuf::from("b.txt")));
    }

    #[test]
    fn short_o_is_offsite_and_takes_no_value() {
        // as in CeWL: "-o URL" is offsite plus the URL, not an output file
        let args = Args::try_parse_from(["cewl-rs", "-o", "http://127.0.0.1/"]).unwrap();
        assert!(args.offsite && args.output.is_none());
        assert_eq!(args.url.unwrap().as_str(), "http://127.0.0.1/");
    }

    #[test]
    fn short_k_is_cewl_keep_not_insecure() {
        // CeWL's -k keeps downloaded documents; it must not turn off TLS checks
        let args = Args::try_parse_from(["cewl-rs", "-k", "http://127.0.0.1/"]).unwrap();
        assert!(!args.to_config().unwrap().insecure);
        let args = Args::try_parse_from(["cewl-rs", "--keep", "http://127.0.0.1/"]).unwrap();
        assert!(!args.to_config().unwrap().insecure);
        let args = Args::try_parse_from(["cewl-rs", "--insecure", "http://127.0.0.1/"]).unwrap();
        assert!(args.to_config().unwrap().insecure);
    }

    #[test]
    fn url_without_scheme_is_http() {
        for (given, want) in [
            ("127.0.0.1:8000", "http://127.0.0.1:8000/"),
            ("localhost:8000/a/b.html", "http://localhost:8000/a/b.html"),
            ("example.test", "http://example.test/"),
            ("HTTPS://example.test/x", "https://example.test/x"),
        ] {
            let args = Args::try_parse_from(["cewl-rs", given]).unwrap();
            assert_eq!(args.url.unwrap().as_str(), want, "{given}");
        }
    }

    fn proxy_of(args: &[&str]) -> Result<Option<String>> {
        let mut argv = vec!["cewl-rs"];
        argv.extend_from_slice(args);
        argv.push("http://127.0.0.1/");
        Ok(Args::try_parse_from(&argv)?.to_config()?.proxy)
    }

    #[test]
    fn cewl_proxy_options() {
        for (args, want) in [
            (&["--proxy_host", "127.0.0.1"][..], "http://127.0.0.1:8080/"),
            (
                &["--proxy-host", "proxy.test", "--proxy-port", "3128"],
                "http://proxy.test:3128/",
            ),
            (
                &["--proxy_host", "::1", "--proxy_port", "1"],
                "http://[::1]:1/",
            ),
            (&["--proxy_host", "[::1]"], "http://[::1]:8080/"),
            (
                &[
                    "--proxy_host",
                    "127.0.0.1",
                    "--proxy_username",
                    "u@x",
                    "--proxy_password",
                    "p:w/",
                ],
                "http://u%40x:p%3Aw%2F@127.0.0.1:8080/",
            ),
            (
                &["--proxy-host", "127.0.0.1", "--proxy-username", "u"],
                "http://u@127.0.0.1:8080/",
            ),
        ] {
            assert_eq!(proxy_of(args).unwrap().as_deref(), Some(want), "{args:?}");
        }
        // without any, the environment variables are used as before
        assert_eq!(proxy_of(&[]).unwrap(), None);
    }

    #[test]
    fn bad_cewl_proxy_options() {
        for args in [
            &["--proxy-host", "a/b"][..],
            &["--proxy-host", "http://127.0.0.1"],
            &["--proxy-host", "u@127.0.0.1"],
            &["--proxy-host", ""],
        ] {
            // a usage error, like a bad --proxy
            let mut argv = vec!["cewl-rs"];
            argv.extend_from_slice(args);
            argv.push("http://127.0.0.1/");
            let err = Args::try_parse_from(&argv).unwrap_err();
            assert_eq!(err.exit_code(), 2, "{args:?}");
            assert!(err.to_string().contains("--proxy-host"), "{args:?}: {err}");
        }
        for args in [
            &["--proxy", "http://127.0.0.1:1", "--proxy-host", "127.0.0.1"][..],
            &["--proxy-port", "1"],
            &["--proxy-username", "u"],
            &["--proxy-host", "h", "--proxy-password", "p"],
            &["--proxy-host", "h", "--proxy-port", "70000"],
        ] {
            let mut argv = vec!["cewl-rs"];
            argv.extend_from_slice(args);
            argv.push("http://127.0.0.1/");
            let err = Args::try_parse_from(&argv).unwrap_err();
            assert_eq!(err.exit_code(), 2, "{args:?}");
        }
    }

    #[test]
    fn authorization_header_conflicts_with_auth_type() {
        let parse = |args: &[&str]| {
            let mut argv = vec!["cewl-rs"];
            argv.extend_from_slice(args);
            argv.push("http://127.0.0.1/");
            Args::try_parse_from(&argv).unwrap()
        };
        let auth = [
            "--auth-type",
            "basic",
            "--auth-user",
            "u",
            "--auth-pass",
            "p",
        ];
        let msg = parse(&[&auth[..], &["-H", "authorization: x"]].concat()).conflict();
        assert!(msg.unwrap().contains("--auth-type"));
        assert_eq!(parse(&auth).conflict(), None);
        assert_eq!(parse(&["-H", "Authorization: x"]).conflict(), None);
        assert_eq!(
            parse(&[&auth[..], &["-H", "X-Authorization: x"]].concat()).conflict(),
            None
        );
    }

    #[test]
    fn completions_without_url() {
        let args = Args::try_parse_from(["cewl-rs", "--completions", "bash"]).unwrap();
        assert!(args.url.is_none());
        assert!(Args::try_parse_from(["cewl-rs"]).is_err());
        assert!(Args::try_parse_from(["cewl-rs", "--man", "http://x.test/"]).is_err());
    }

    #[test]
    fn config_needs_a_url() {
        let args = Args::try_parse_from(["cewl-rs", "--man"]).unwrap();
        let err = args.to_config().unwrap_err();
        assert_eq!(err.to_string(), "missing URL");
    }

    #[test]
    fn http_proxies_are_accepted() {
        for p in [
            "http://127.0.0.1:8080",
            "HTTPS://u:p@127.0.0.1:8443",
            "127.0.0.1:8080",
        ] {
            let args = Args::try_parse_from(["cewl-rs", "--proxy", p, "http://127.0.0.1/"]);
            assert_eq!(args.unwrap().to_config().unwrap().proxy.as_deref(), Some(p));
        }
    }

    #[test]
    fn bad_values_are_usage_errors() {
        // clap exits with status 2 for these
        for args in [
            &["cewl-rs", "not a url"][..],
            &["cewl-rs", "ftp://127.0.0.1/"],
            &["cewl-rs", "-H", "NoColon", "http://127.0.0.1/"],
            &["cewl-rs", "-H", "Bad Name: x", "http://127.0.0.1/"],
            &["cewl-rs", "--proxy", "::bad", "http://127.0.0.1/"],
            &[
                "cewl-rs",
                "--proxy",
                "socks5://127.0.0.1:1080",
                "http://127.0.0.1/",
            ],
            &["cewl-rs", "-u", "bad\nagent", "http://127.0.0.1/"],
            &["cewl-rs", "--timeout", "0", "http://127.0.0.1/"],
            &["cewl-rs", "--max-pages", "0", "http://127.0.0.1/"],
            &["cewl-rs", "-t", "0", "http://127.0.0.1/"],
            &["cewl-rs", "--max-pages", "-1", "http://127.0.0.1/"],
            &["cewl-rs", "--timeout", "ten", "http://127.0.0.1/"],
            &["cewl-rs", "-g", "0", "http://127.0.0.1/"],
            &["cewl-rs", "--allowed", "(", "http://127.0.0.1/"],
            // auth needs all three, and a known type
            &["cewl-rs", "--auth-type", "basic", "http://127.0.0.1/"],
            &[
                "cewl-rs",
                "--auth-user",
                "u",
                "--auth-pass",
                "p",
                "http://127.0.0.1/",
            ],
            &[
                "cewl-rs",
                "--auth-type",
                "ntlm",
                "--auth-user",
                "u",
                "--auth-pass",
                "p",
                "http://127.0.0.1/",
            ],
        ] {
            let err = Args::try_parse_from(args).unwrap_err();
            assert_eq!(err.exit_code(), 2, "{args:?}");
        }
    }

    #[test]
    fn meta_options() {
        let cfg = |args: &[&str]| Args::try_parse_from(args).unwrap().to_config().unwrap();
        assert!(!cfg(&["cewl-rs", "http://127.0.0.1/"]).meta);
        assert!(cfg(&["cewl-rs", "-a", "http://127.0.0.1/"]).meta);
        assert!(cfg(&["cewl-rs", "--meta", "http://127.0.0.1/"]).meta);
        // CeWL's spellings; --meta_file implies -a, --meta-temp-dir is ignored
        assert!(cfg(&["cewl-rs", "--meta_file", "m.txt", "http://127.0.0.1/"]).meta);
        assert!(!cfg(&["cewl-rs", "--meta-temp-dir", "/nope", "http://127.0.0.1/"]).meta);
    }

    #[test]
    fn groups() {
        let cfg = |args: &[&str]| Args::try_parse_from(args).unwrap().to_config().unwrap();
        assert_eq!(cfg(&["cewl-rs", "http://127.0.0.1/"]).groups, 0);
        assert_eq!(cfg(&["cewl-rs", "-g", "3", "http://127.0.0.1/"]).groups, 3);
        assert_eq!(
            cfg(&["cewl-rs", "--groups", "2", "http://127.0.0.1/"]).groups,
            2
        );
    }

    #[test]
    fn exclude_file_and_allowed() {
        let dir = std::env::temp_dir().join(format!("cewl-rs-exclude-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("exclude.txt");
        std::fs::write(&file, "/logout\n\n  /search?q=1  \n").unwrap();

        let args = Args::try_parse_from([
            "cewl-rs",
            "--exclude",
            file.to_str().unwrap(),
            "--allowed",
            "^/blog/",
            "http://127.0.0.1/",
        ])
        .unwrap();
        let cfg = args.to_config().unwrap();
        let mut exclude: Vec<&str> = cfg.exclude.iter().map(String::as_str).collect();
        exclude.sort();
        assert_eq!(exclude, ["/logout", "/search?q=1"]);
        assert!(cfg.allowed.unwrap().is_match("/blog/x"));

        let missing = dir.join("missing.txt");
        let args = Args::try_parse_from([
            "cewl-rs",
            "--exclude",
            missing.to_str().unwrap(),
            "http://127.0.0.1/",
        ])
        .unwrap();
        let err = args.to_config().unwrap_err();
        assert!(
            format!("{err:#}").contains("can't read exclude file"),
            "{err:#}"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn incomplete_auth_errors_name_what_is_missing() {
        for (args, msg) in [
            (&["--auth-type", "basic"][..], "--auth-user"),
            (
                &["--auth-type", "digest", "--auth-user", "a"],
                "--auth-pass",
            ),
            (&["--auth_user", "a", "--auth_pass", "p"], "--auth-type"),
            (
                &[
                    "--auth-type",
                    "ntlm",
                    "--auth-user",
                    "a",
                    "--auth-pass",
                    "p",
                ],
                "digest",
            ),
        ] {
            let mut argv = vec!["cewl-rs"];
            argv.extend_from_slice(args);
            argv.push("http://127.0.0.1/");
            let err = Args::try_parse_from(&argv).unwrap_err();
            assert_eq!(err.exit_code(), 2, "{args:?}");
            let text = err.to_string();
            assert!(text.contains(msg), "{args:?}: {text}");
        }
    }

    #[test]
    fn auth_options() {
        let cfg = |args: &[&str]| Args::try_parse_from(args).unwrap().to_config().unwrap();
        assert!(cfg(&["cewl-rs", "http://127.0.0.1/"]).auth.is_none());
        // CeWL's spellings, and the type in any case
        let auth = cfg(&[
            "cewl-rs",
            "--auth_type",
            "Digest",
            "--auth_user",
            "admin",
            "--auth_pass",
            "secret",
            "http://127.0.0.1/",
        ])
        .auth
        .unwrap();
        assert_eq!(auth.kind, AuthType::Digest);
        assert_eq!(
            (auth.user.as_str(), auth.pass.as_str()),
            ("admin", "secret")
        );
        let auth = cfg(&[
            "cewl-rs",
            "--auth-type",
            "basic",
            "--auth-user",
            "a",
            "--auth-pass",
            "b",
            "http://127.0.0.1/",
        ])
        .auth
        .unwrap();
        assert_eq!(auth.kind, AuthType::Basic);
    }
}
