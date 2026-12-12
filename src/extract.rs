use scraper::{ElementRef, Html, Node};
use url::Url;

const SKIP_TAGS: &[&str] = &["script", "style", "template", "noscript"];
/// Elements that sit inside a line of text. Text on either side of them is
/// joined, so `Hel<b>lo</b>` gives "Hello"; any other element breaks the text.
const INLINE_TAGS: &[&str] = &[
    "a", "abbr", "b", "bdi", "bdo", "cite", "code", "data", "del", "dfn", "em", "font", "i", "ins",
    "kbd", "mark", "q", "s", "samp", "small", "span", "strike", "strong", "sub", "sup", "time",
    "tt", "u", "var", "wbr",
];
const LINK_ATTRS: &[(&str, &str)] = &[
    ("a", "href"),
    ("area", "href"),
    ("frame", "src"),
    ("iframe", "src"),
];

#[derive(Debug, Default)]
pub struct Page {
    pub text: Vec<String>,
    pub links: Vec<Url>,
    pub emails: Vec<String>,
}

/// Pulls visible text, links and mailto addresses out of an HTML document.
/// With `attrs`, alt/title attributes and meta description/keywords are added to the text.
pub fn parse_html(body: &str, page_url: &Url, attrs: bool) -> Page {
    let doc = Html::parse_document(body);
    let mut page = Page::default();

    let base = doc
        .select(&scraper::Selector::parse("base[href]").unwrap())
        .next()
        .and_then(|b| page_url.join(b.attr("href")?).ok())
        .unwrap_or_else(|| page_url.clone());

    let mut line = String::new();
    walk(doc.root_element(), &base, attrs, &mut page, &mut line);
    flush(&mut line, &mut page);

    let mut emails: Vec<String> = page.text.iter().flat_map(|t| find_emails(t)).collect();
    emails.append(&mut page.emails);
    emails.sort();
    emails.dedup();
    page.emails = emails;
    page
}

/// Moves the text gathered so far into `page.text`.
fn flush(line: &mut String, page: &mut Page) {
    let t = line.trim();
    if !t.is_empty() {
        page.text.push(t.to_string());
    }
    line.clear();
}

fn walk(el: ElementRef, base: &Url, attrs: bool, page: &mut Page, line: &mut String) {
    let name = el.value().name();
    let inline = INLINE_TAGS.contains(&name);
    if !inline {
        flush(line, page);
    }
    if SKIP_TAGS.contains(&name) {
        return;
    }

    for (tag, attr) in LINK_ATTRS {
        if name == *tag
            && let Some(href) = el.attr(attr)
        {
            push_link(href, base, page);
        }
    }

    if attrs {
        for a in ["alt", "title"] {
            if let Some(v) = el.attr(a) {
                page.text.push(v.to_string());
            }
        }
        if name == "meta" {
            let meta_name = el.attr("name").unwrap_or_default().to_ascii_lowercase();
            if (meta_name == "description" || meta_name == "keywords")
                && let Some(content) = el.attr("content")
            {
                page.text.push(content.to_string());
            }
        }
    }

    for child in el.children() {
        match child.value() {
            Node::Text(t) => line.push_str(t),
            Node::Element(_) => {
                if let Some(child_el) = ElementRef::wrap(child) {
                    walk(child_el, base, attrs, page, line);
                }
            }
            _ => {}
        }
    }
    if !inline {
        flush(line, page);
    }
}

fn push_link(href: &str, base: &Url, page: &mut Page) {
    let href = href.trim();
    if let Some(rest) = href
        .get(..7)
        .filter(|p| p.eq_ignore_ascii_case("mailto:"))
        .map(|_| &href[7..])
    {
        let addr = rest.split('?').next().unwrap_or_default();
        page.emails.extend(find_emails(addr));
        return;
    }
    if let Ok(mut url) = base.join(href)
        && matches!(url.scheme(), "http" | "https")
    {
        url.set_fragment(None);
        page.links.push(url);
    }
}

fn is_local_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || "._%+-".contains(c)
}

fn is_domain_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-' || c == '.'
}

/// Finds plain email addresses in text. Results are lowercased.
pub fn find_emails(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (at, _) in text.match_indices('@') {
        let start = text[..at]
            .char_indices()
            .rev()
            .take_while(|(_, c)| is_local_char(*c))
            .last()
            .map_or(at, |(i, _)| i);
        let end = text[at + 1..]
            .char_indices()
            .take_while(|(_, c)| is_domain_char(*c))
            .last()
            .map_or(at + 1, |(i, c)| at + 1 + i + c.len_utf8());

        let local = text[start..at].trim_start_matches('.');
        let domain = text[at + 1..end].trim_end_matches(['.', '-']);
        if local.is_empty() || domain.starts_with(['.', '-']) {
            continue;
        }
        let Some((_, tld)) = domain.rsplit_once('.') else {
            continue;
        };
        if tld.len() < 2 || !tld.chars().all(|c| c.is_ascii_alphabetic()) {
            continue;
        }
        out.push(format!("{local}@{domain}").to_lowercase());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url() -> Url {
        Url::parse("http://example.test/dir/page.html").unwrap()
    }

    #[test]
    fn skips_script_and_style() {
        let html = r#"<html><head><title>Title here</title><style>.cls { color: red }</style>
            <script>var hidden = "secret";</script></head>
            <body><p>Visible <b>text</b></p><noscript>enable js</noscript></body></html>"#;
        let page = parse_html(html, &url(), false);
        assert_eq!(page.text, ["Title here", "Visible text"]);
    }

    #[test]
    fn inline_tags_dont_split_words() {
        let html = r#"<p>Hel<b>lo</b> <span>wor</span>ld<br>next</p><div>block</div>
            <p>Mail me@<i>example.test</i></p>"#;
        let page = parse_html(html, &url(), false);
        assert_eq!(
            page.text,
            ["Hello world", "next", "block", "Mail me@example.test"]
        );
        assert_eq!(page.emails, ["me@example.test"]);
    }

    #[test]
    fn resolves_links() {
        let html = r##"<a href="other.html#frag">x</a><a href="/root">y</a>
            <a href="https://elsewhere.test/">z</a><a href="javascript:void(0)">j</a>
            <a href="#top">t</a><iframe src="frame.html"></iframe>"##;
        let page = parse_html(html, &url(), false);
        let links: Vec<_> = page.links.iter().map(Url::as_str).collect();
        assert_eq!(
            links,
            [
                "http://example.test/dir/other.html",
                "http://example.test/root",
                "https://elsewhere.test/",
                "http://example.test/dir/page.html",
                "http://example.test/dir/frame.html",
            ]
        );
    }

    #[test]
    fn honors_base_href() {
        let html = r#"<head><base href="http://example.test/other/"></head><a href="a.html">a</a>"#;
        let page = parse_html(html, &url(), false);
        assert_eq!(page.links[0].as_str(), "http://example.test/other/a.html");
    }

    #[test]
    fn attributes_only_when_enabled() {
        let html = r#"<head><meta name="description" content="Meta words">
            <meta name="robots" content="noindex"></head>
            <body><img alt="Alt words"><a title="Title words" href="/">link</a></body>"#;
        assert_eq!(parse_html(html, &url(), false).text, ["link"]);
        assert_eq!(
            parse_html(html, &url(), true).text,
            ["Meta words", "Alt words", "Title words", "link"]
        );
    }

    #[test]
    fn emails_from_text_and_mailto() {
        let html = r#"<p>Write to Sales@Example.test.</p>
            <a href="mailto:info@example.test?subject=hi">mail us</a>"#;
        let page = parse_html(html, &url(), false);
        assert_eq!(page.emails, ["info@example.test", "sales@example.test"]);
    }

    #[test]
    fn email_edge_cases() {
        assert_eq!(
            find_emails("a.b+c@sub.example.org,"),
            ["a.b+c@sub.example.org"]
        );
        assert!(find_emails("user@localhost").is_empty());
        assert!(find_emails("@example.com").is_empty());
        assert!(find_emails("x@1.2").is_empty());
        assert_eq!(find_emails("one@a.io two@b.io"), ["one@a.io", "two@b.io"]);
    }
}
