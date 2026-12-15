//! Property tests for word splitting, email extraction, charset detection,
//! link extraction, robots.txt matching and document metadata.

use std::collections::HashMap;

use cewl_rs::crawl::sorted_words;
use cewl_rs::extract::{decode_html, find_emails, parse_html};
use cewl_rs::meta;
use cewl_rs::robots::Robots;
use cewl_rs::words::{WordOptions, tokenize};
use proptest::prelude::*;
use url::Url;

fn config() -> ProptestConfig {
    ProptestConfig {
        cases: 256,
        // failures are kept as unit tests instead of regression files
        failure_persistence: None,
        ..ProptestConfig::default()
    }
}

/// Text mixing ASCII, punctuation, digits, apostrophes and letters whose
/// lowercase form has a different length.
fn text() -> impl Strategy<Value = String> {
    let pieces = prop::sample::select(vec![
        "a", "B", "z", "Q", "é", "É", "ß", "ẞ", "İ", "Σ", "ς", "К", "ж", "1", "٣", " ", " ", "\n",
        ".", ",", "-", "'", "\u{2019}", "@", "!", "_", "/", "हि", "\u{301}", "😀", "ﬃ",
    ]);
    prop::collection::vec(pieces, 0..40).prop_map(|v| v.concat())
}

/// Lowercased letter by letter, as --lowercase does (like CeWL).
fn lower(s: &str) -> String {
    s.chars().flat_map(char::to_lowercase).collect()
}

fn word_options() -> impl Strategy<Value = WordOptions> {
    (
        0usize..6,
        prop::option::of(0usize..10),
        any::<bool>(),
        any::<bool>(),
    )
        .prop_map(|(min_len, max_len, lowercase, with_numbers)| WordOptions {
            min_len,
            max_len,
            lowercase,
            with_numbers,
            convert_umlauts: false,
        })
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn tokenize_never_panics(s in any::<String>(), opts in word_options()) {
        tokenize(&s, &opts);
    }

    #[test]
    fn words_follow_the_options(s in text(), opts in word_options()) {
        let haystack = if opts.lowercase { lower(&s) } else { s.clone() };
        for w in tokenize(&s, &opts) {
            let len = w.chars().count();
            prop_assert!(len >= opts.min_len, "{w:?} shorter than {}", opts.min_len);
            prop_assert!(opts.max_len.is_none_or(|m| len <= m), "{w:?} longer than {:?}", opts.max_len);
            prop_assert!(w.chars().any(char::is_alphanumeric), "{w:?}");
            prop_assert!(opts.with_numbers || !w.chars().any(char::is_numeric), "{w:?}");
            prop_assert!(!opts.lowercase || w.to_lowercase() == w, "{w:?}");
            prop_assert!(!w.contains(['\'', '\u{2019}']), "{w:?}");
            prop_assert!(!w.contains(char::is_whitespace), "{w:?}");
            if !opts.lowercase {
                prop_assert!(haystack.contains(&w), "{w:?} not in {s:?}");
            }
        }
    }

    #[test]
    fn converted_umlauts_are_plain_words_with_replacements(
        s in prop::collection::vec(
            prop::sample::select(vec!["a", "Ä", "ä", "Ö", "ö", "Ü", "ü", "ß", "ẞ", "é", "1", " ", ".", "'"]),
            0..30,
        ).prop_map(|v| v.concat()),
        lowercase in any::<bool>(),
    ) {
        let plain = WordOptions { min_len: 0, lowercase, ..WordOptions::default() };
        let want: Vec<String> = tokenize(&s, &plain)
            .into_iter()
            .map(|w| {
                w.replace('ä', "ae").replace('ö', "oe").replace('ü', "ue")
                    .replace('Ä', "Ae").replace('Ö', "Oe").replace('Ü', "Ue")
                    .replace('ß', "ss")
            })
            .map(|w| if lowercase { lower(&w) } else { w })
            .collect();
        let converted = WordOptions { convert_umlauts: true, ..plain };
        prop_assert_eq!(tokenize(&s, &converted), want);
    }

    #[test]
    fn lowercase_is_lowercased_plain_words(s in text(), opts in word_options()) {
        // --lowercase gives the same words as without it, lowercased, with the
        // length limits applied to the lowercased word.
        let plain = WordOptions { min_len: 0, max_len: None, lowercase: false, ..opts.clone() };
        let want: Vec<String> = tokenize(&s, &plain)
            .into_iter()
            .map(|w| lower(&w))
            .filter(|w| {
                let len = w.chars().count();
                len >= opts.min_len && opts.max_len.is_none_or(|m| len <= m)
            })
            .collect();
        let lower = WordOptions { lowercase: true, ..opts };
        prop_assert_eq!(tokenize(&s, &lower), want);
    }

    #[test]
    fn sorted_words_orders_by_count_then_word(
        words in prop::collection::hash_map("[a-dA-D]{1,3}", 1usize..5, 0..30)
    ) {
        let list = sorted_words(&words);
        prop_assert_eq!(list.len(), words.len());
        for (w, c) in &list {
            prop_assert_eq!(words[*w], *c);
        }
        for pair in list.windows(2) {
            let ((wa, ca), (wb, cb)) = (pair[0], pair[1]);
            prop_assert!(ca > cb || (ca == cb && wa < wb), "{pair:?}");
        }
        // a new map has its own hasher, so likely another iteration order
        let again: HashMap<String, usize> = words.iter().map(|(w, c)| (w.clone(), *c)).collect();
        prop_assert_eq!(sorted_words(&again), list);
    }

    #[test]
    fn find_emails_never_panics_and_finds_only_text(s in any::<String>()) {
        for e in find_emails(&s) {
            check_email(&e, &s)?;
        }
    }

    #[test]
    fn find_emails_in_email_like_text(
        s in "[a-zA-Z0-9.@ _%+-]{0,12}(@[a-zA-Z0-9.-]{0,10}(\\.[a-zA-Z]{0,4})?)?[ .,;éß<>]{0,3}"
    ) {
        for e in find_emails(&s) {
            check_email(&e, &s)?;
        }
    }

    #[test]
    fn finds_well_formed_emails(
        local in "[a-z0-9_%+-]([a-z0-9._%+-]{0,8}[a-z0-9_%+-])?",
        domain in "[a-z0-9]([a-z0-9-]{0,6}[a-z0-9])?(\\.[a-z0-9]([a-z0-9-]{0,6}[a-z0-9])?){0,2}",
        tld in "[a-z]{2,6}",
        before in "[ ,;:<(\"]{0,2}",
        after in "[ ,;:>)\"]{0,2}",
    ) {
        let email = format!("{local}@{domain}.{tld}");
        let text = format!("{before}{}{after}", email.to_uppercase());
        prop_assert_eq!(find_emails(&text), vec![email]);
    }

    #[test]
    fn decode_html_never_panics(body in prop::collection::vec(any::<u8>(), 0..2048), ct in any::<String>()) {
        decode_html(&body, &ct);
    }

    #[test]
    fn meta_charset_scan_never_panics(
        pre in "[ <>a-z=\"';/é]{0,20}",
        label in "[a-zA-Z0-9_ =\"'/;-]{0,16}",
        post in prop::collection::vec(any::<u8>(), 0..64),
    ) {
        let mut body = format!("{pre}<meta charset{label}").into_bytes();
        body.extend(post);
        decode_html(&body, "text/html");
        decode_html(&body, &format!("text/html; charset={label}"));
    }

    #[test]
    fn ascii_bodies_decode_unchanged(body in "[ -~\n]{0,200}") {
        prop_assert_eq!(decode_html(body.as_bytes(), "text/html"), body);
    }

    #[test]
    fn parse_html_never_panics(body in any::<String>()) {
        let url = Url::parse("http://127.0.0.1/dir/page.html").unwrap();
        parse_html(&body, &url, true);
    }

    #[test]
    fn links_are_http_without_fragments_and_stable(
        href in "[a-z:/.?#%@=&é ]{0,24}",
        base in prop::option::of("[a-z:/.]{0,16}"),
    ) {
        let page = Url::parse("http://127.0.0.1/dir/page.html").unwrap();
        let head = base.map(|b| format!(r#"<base href="{b}">"#)).unwrap_or_default();
        let html = format!(r#"<head>{head}</head><a href="{href}">x</a>"#);
        for link in parse_html(&html, &page, false).links {
            prop_assert!(matches!(link.scheme(), "http" | "https"), "{link}");
            prop_assert!(link.fragment().is_none(), "{link}");
            // resolving a resolved link again gives the same URL
            let again = parse_html(&format!(r#"<a href="{link}">x</a>"#), &page, false).links;
            prop_assert_eq!(again, vec![link.clone()]);
            prop_assert_eq!(Url::parse(link.as_str()).unwrap(), link);
        }
    }

    #[test]
    fn robots_parse_never_panics(text in any::<String>(), ua in "[ -~]{0,20}", path in any::<String>()) {
        Robots::parse(&text, &ua).allowed(&path);
    }

    #[test]
    fn robots_matches_reference(
        rules in prop::collection::vec((any::<bool>(), rule_pattern()), 0..6),
        path in url_path(),
    ) {
        let mut txt = String::from("User-agent: *\n");
        for (allow, pattern) in &rules {
            txt.push_str(if *allow { "Allow: " } else { "Disallow: " });
            txt.push_str(pattern);
            txt.push('\n');
        }
        let robots = Robots::parse(&txt, "cewl-rs/0.1.0");
        prop_assert_eq!(robots.allowed(&path), reference::allowed(&rules, &path), "{} {}", txt, path);
    }

    #[test]
    fn robots_groups_match_reference(
        groups in prop::collection::vec(
            (prop::collection::vec(agent(), 1..3), prop::collection::vec((any::<bool>(), rule_pattern()), 0..3)),
            0..4,
        ),
        path in url_path(),
    ) {
        let mut txt = String::new();
        for (agents, rules) in &groups {
            for a in agents {
                txt.push_str(&format!("User-agent: {a}\n"));
            }
            for (allow, pattern) in rules {
                txt.push_str(&format!("{}: {pattern}\n", if *allow { "Allow" } else { "Disallow" }));
            }
            txt.push('\n');
        }
        // A group without rules runs into the next one: user-agent lines are
        // only ended by a rule, not by an empty line (RFC 9309, 2.2).
        let mut merged: Vec<Group> = Vec::new();
        for (agents, rules) in groups {
            match merged.last_mut() {
                Some((prev, prev_rules)) if prev_rules.is_empty() => {
                    prev.extend(agents);
                    prev_rules.extend(rules);
                }
                _ => merged.push((agents, rules)),
            }
        }
        let groups = merged;
        // RFC 9309 2.2.1: the groups naming the crawler, or else the * groups, combined.
        let ours = |a: &String| a.eq_ignore_ascii_case("cewl-rs");
        let specific = groups.iter().any(|(agents, _)| agents.iter().any(ours));
        let rules: Vec<(bool, String)> = groups
            .iter()
            .filter(|(agents, _)| agents.iter().any(|a| if specific { ours(a) } else { a == "*" }))
            .flat_map(|(_, rules)| rules.iter().cloned())
            .collect();
        let robots = Robots::parse(&txt, "cewl-rs/0.1.0 (+https://x.test)");
        prop_assert_eq!(robots.allowed(&path), reference::allowed(&rules, &path), "{} {}", txt, path);
    }
}

/// User-agent lines and (allow, pattern) rules.
type Group = (Vec<String>, Vec<(bool, String)>);

fn agent() -> impl Strategy<Value = String> {
    prop::sample::select(vec!["*", "cewl-rs", "CEWL-RS", "otherbot", "cewl"]).prop_map(String::from)
}

fn rule_pattern() -> impl Strategy<Value = String> {
    let pieces = prop::sample::select(vec![
        "a", "b", "A", "~", "/", "/", "*", "$", "%61", "%2F", "%7e", "%7E", "%c3%a9", "é", "?",
        "=", "%",
    ]);
    prop::collection::vec(pieces, 1..6).prop_map(|v| format!("/{}", v.concat()))
}

/// A path and query as the url crate writes it: non-ASCII is percent-encoded.
fn url_path() -> impl Strategy<Value = String> {
    let pieces = prop::sample::select(vec![
        "a", "b", "A", "~", "/", "/", "%61", "%2F", "%7E", "%7e", "%C3%A9", "?", "=", "$", "*",
    ]);
    prop::collection::vec(pieces, 0..8).prop_map(|v| {
        let raw = format!("/{}", v.concat());
        let url = Url::parse(&format!("http://127.0.0.1{raw}")).unwrap();
        match url.query() {
            Some(q) => format!("{}?{q}", url.path()),
            None => url.path().to_string(),
        }
    })
}

fn check_email(e: &str, text: &str) -> Result<(), TestCaseError> {
    prop_assert_eq!(e.matches('@').count(), 1, "{}", e);
    let (local, domain) = e.split_once('@').unwrap();
    prop_assert!(!local.is_empty() && !local.starts_with('.'), "{e}");
    prop_assert!(
        !domain.starts_with(['.', '-']) && !domain.ends_with(['.', '-']),
        "{e}"
    );
    let tld = domain.rsplit_once('.').map(|(_, t)| t).unwrap_or_default();
    prop_assert!(
        tld.len() >= 2 && tld.chars().all(|c| c.is_ascii_lowercase()),
        "{e}"
    );
    prop_assert!(e.is_ascii() && e.to_ascii_lowercase() == e, "{e}");
    prop_assert!(text.to_ascii_lowercase().contains(e), "{e} not in {text:?}");
    Ok(())
}

/// A small, slow, obviously correct RFC 9309 matcher.
mod reference {
    /// Percent-encodes non-ASCII octets, uppercases escapes and decodes
    /// escapes of unreserved characters (RFC 9309 2.2.2).
    fn normalize(s: &str) -> Vec<u8> {
        let b = s.as_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        while i < b.len() {
            let hex = |c: u8| (c as char).to_digit(16);
            if b[i] == b'%'
                && i + 2 < b.len()
                && let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2]))
            {
                let c = (h * 16 + l) as u8;
                if c.is_ascii_alphanumeric() || b"-._~".contains(&c) {
                    out.push(c);
                } else {
                    out.extend(format!("%{c:02X}").bytes());
                }
                i += 3;
            } else if b[i] >= 0x80 {
                out.extend(format!("%{:02X}", b[i]).bytes());
                i += 1;
            } else {
                out.push(b[i]);
                i += 1;
            }
        }
        out
    }

    /// `*` matches any run of octets, a final `$` anchors the end.
    fn glob(p: &[u8], s: &[u8], anchored: bool) -> bool {
        match p.split_first() {
            None => !anchored || s.is_empty(),
            Some((b'*', rest)) => (0..=s.len()).any(|i| glob(rest, &s[i..], anchored)),
            Some((c, rest)) => s.first() == Some(c) && glob(rest, &s[1..], anchored),
        }
    }

    fn matches(pattern: &str, path: &str) -> Option<usize> {
        let p = normalize(pattern);
        let (p, anchored) = match p.strip_suffix(b"$") {
            Some(p) => (p.to_vec(), true),
            None => (p, false),
        };
        glob(&p, &normalize(path), anchored).then_some(normalize(pattern).len())
    }

    pub fn allowed(rules: &[(bool, String)], path: &str) -> bool {
        let mut best: Option<(usize, bool)> = None;
        for (allow, pattern) in rules {
            if let Some(len) = matches(pattern, path) {
                best = match best {
                    Some((l, a)) if l > len || (l == len && a) => Some((l, a)),
                    _ => Some((len, *allow)),
                };
            }
        }
        best.is_none_or(|(_, allow)| allow)
    }
}

/// Serves `pages` on a random 127.0.0.1 port: `/` links to `/1`, `/2`, ...
async fn serve_pages(pages: Vec<String>) -> u16 {
    use axum::extract::Path;
    use axum::response::Html;
    use axum::routing::get;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let links: String = (1..pages.len())
        .map(|i| format!(r#"<a href="/{i}"></a>"#))
        .collect();
    let home = format!("<p>{}</p>{links}", pages[0]);
    let app = axum::Router::new()
        .route("/", get(move || async move { Html(home) }))
        .route(
            "/{n}",
            get(move |Path(n): Path<usize>| async move { Html(format!("<p>{}</p>", pages[n])) }),
        );
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    port
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 24, ..config() })]

    #[test]
    fn crawl_counts_every_word_of_each_distinct_page(
        pages in prop::collection::vec(text(), 1..5),
        opts in word_options(),
    ) {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let result = rt.block_on(async {
            let port = serve_pages(pages.clone()).await;
            let mut cfg = cewl_rs::crawl::Config::new(Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap());
            cfg.depth = 1;
            cfg.robots = false;
            cfg.env_proxy = false;
            cfg.words = opts.clone();
            cewl_rs::crawl::crawl(&cfg).await.unwrap()
        });

        // the home page is unique because of its links; the others count once per body
        let mut bodies: Vec<&String> = pages[1..].iter().collect();
        bodies.sort();
        bodies.dedup();
        bodies.push(&pages[0]);
        prop_assert_eq!(result.pages.len(), bodies.len());

        let mut want: HashMap<String, usize> = HashMap::new();
        for b in bodies {
            for w in tokenize(b.trim(), &opts) {
                *want.entry(w).or_default() += 1;
            }
        }
        prop_assert_eq!(&result.words, &want);

        let mut out = Vec::new();
        cewl_rs::output::write_words(&mut out, &result, true).unwrap();
        let out = String::from_utf8(out).unwrap();
        prop_assert_eq!(out.lines().count(), want.len());
        for line in out.lines() {
            let (w, c) = line.rsplit_once(", ").unwrap();
            prop_assert_eq!(want[w].to_string(), c);
        }
    }
}

/// Valid documents of each kind -a reads, to corrupt.
fn documents() -> Vec<Vec<u8>> {
    use std::io::Write;
    let pdf = b"%PDF-1.4\n1 0 obj << /Author (A \\(b\\) \\101) /Creator <FEFF0041> >> endobj\n\
        <dc:creator><rdf:Seq><rdf:li>X &amp; Y</rdf:li></rdf:Seq></dc:creator>\n\
        trailer << /Info 1 0 R >>"
        .to_vec();

    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    zip.start_file("docProps/core.xml", opts).unwrap();
    zip.write_all(b"<cp:coreProperties><dc:creator>Zed</dc:creator></cp:coreProperties>")
        .unwrap();
    let docx = zip.finish().unwrap().into_inner();

    let mut cfb = cfb::CompoundFile::create(std::io::Cursor::new(Vec::new())).unwrap();
    let mut summary = vec![0xFE, 0xFF, 0, 0, 0, 0, 0, 0];
    summary.extend_from_slice(&[0; 20]);
    summary.extend_from_slice(&[0; 16]);
    summary.extend_from_slice(&48u32.to_le_bytes());
    summary.extend_from_slice(&[64, 0, 0, 0, 1, 0, 0, 0, 4, 0, 0, 0, 16, 0, 0, 0]);
    summary.extend_from_slice(&[0x1E, 0, 0, 0, 4, 0, 0, 0, b'O', b'l', b'e', 0]);
    cfb.create_stream("\u{5}SummaryInformation")
        .unwrap()
        .write_all(&summary)
        .unwrap();
    cfb.flush().unwrap();
    let doc = cfb.into_inner().into_inner();
    vec![pdf, docx, doc]
}

proptest! {
    #![proptest_config(config())]

    /// Any bytes, also after each format's magic number, give a list of
    /// names without panicking.
    #[test]
    fn meta_never_panics_on_random_bytes(
        magic in prop::sample::select(vec![
            &b""[..],
            b"%PDF",
            b"PK\x03\x04",
            &[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1],
        ]),
        body in prop::collection::vec(any::<u8>(), 0..2048),
    ) {
        let mut bytes = magic.to_vec();
        bytes.extend_from_slice(&body);
        for name in meta::extract(&bytes) {
            prop_assert!(!name.is_empty());
        }
    }

    /// Real documents with bytes overwritten or cut short don't panic either.
    #[test]
    fn meta_never_panics_on_corrupted_documents(
        which in 0usize..3,
        edits in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 0..16),
        cut in any::<prop::sample::Index>(),
        truncate in any::<bool>(),
    ) {
        let mut bytes = documents().swap_remove(which);
        for (at, b) in edits {
            let i = at.index(bytes.len());
            bytes[i] = b;
        }
        if truncate {
            bytes.truncate(cut.index(bytes.len() + 1));
        }
        let _ = meta::extract(&bytes);
    }
}

#[test]
fn meta_fixtures_parse_uncorrupted() {
    let names: Vec<Vec<String>> = documents().iter().map(|d| meta::extract(d)).collect();
    assert_eq!(names[0], ["A (b) A", "A", "X & Y"]);
    assert_eq!(names[1], ["Zed"]);
    assert_eq!(names[2], ["Ole"]);
}
