use std::borrow::Cow;
use std::cell::{Cell, Ref};
use std::rc::Rc;

use encoding_rs::{Encoding, UTF_8, WINDOWS_1252};
use html5ever::tendril::StrTendril;
use html5ever::tokenizer::{BufferQueue, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer};
use html5ever::tree_builder::{ElementFlags, NodeOrText, QuirksMode, TreeBuilder, TreeSink};
use html5ever::{Attribute, ParseOpts, QualName, TokenizerResult};
use scraper::{ElementRef, Html, HtmlTreeSink, Node};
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

/// Decodes an HTML body. The encoding comes from a byte order mark, the
/// charset in the Content-Type header or a `<meta>` tag near the start of the
/// page, in that order. Without any, it's UTF-8 if the bytes are, else
/// windows-1252, as browsers fall back to.
pub fn decode_html(body: &[u8], content_type: &str) -> String {
    let encoding = Encoding::for_bom(body)
        .map(|(e, _)| e)
        .or_else(|| charset_param(content_type))
        .or_else(|| meta_charset(body))
        .unwrap_or_else(|| if is_utf8(body) { UTF_8 } else { WINDOWS_1252 });
    encoding.decode(body).0.into_owned()
}

/// Whether the bytes are UTF-8, allowing a character cut off at the end (a
/// page is only read up to a limit).
fn is_utf8(body: &[u8]) -> bool {
    match std::str::from_utf8(body) {
        Ok(_) => true,
        Err(e) => e.error_len().is_none(),
    }
}

fn charset_param(content_type: &str) -> Option<&'static Encoding> {
    content_type.split(';').skip(1).find_map(|p| {
        let (k, v) = p.split_once('=')?;
        k.trim()
            .eq_ignore_ascii_case("charset")
            .then(|| Encoding::for_label(v.trim().trim_matches(['"', '\'']).as_bytes()))?
    })
}

/// Looks for `<meta charset=...>` or `<meta http-equiv=content-type
/// content="...; charset=...">` in the first 1024 bytes.
fn meta_charset(body: &[u8]) -> Option<&'static Encoding> {
    let head = String::from_utf8_lossy(&body[..body.len().min(1024)]).to_ascii_lowercase();
    head.match_indices("<meta").find_map(|(i, _)| {
        let tag = &head[i..];
        let tag = &tag[..tag.find('>').unwrap_or(tag.len())];
        let at = tag.find("charset")? + "charset".len();
        let value = tag[at..].trim_start().strip_prefix('=')?.trim_start();
        let value = value.trim_start_matches(['"', '\'']);
        let end = value
            .find(|c: char| c.is_ascii_whitespace() || "\"';/>".contains(c))
            .unwrap_or(value.len());
        // A page can't really be UTF-16 if this ASCII scan found the tag;
        // output_encoding() maps it to UTF-8.
        Encoding::for_label(&value.as_bytes()[..end]).map(Encoding::output_encoding)
    })
}

/// Pulls visible text, links and mailto addresses out of an HTML document.
/// With `attrs`, alt/title attributes and meta description/keywords are added to the text.
pub fn parse_html(body: &str, page_url: &Url, attrs: bool) -> Page {
    let doc = parse_document(body, PARSE_BUDGET);
    let mut page = Page::default();

    // Like browsers, a data: or javascript: base is ignored.
    let base = doc
        .select(&scraper::Selector::parse("base[href]").unwrap())
        .next()
        .and_then(|b| page_url.join(b.attr("href")?).ok())
        .filter(|b| !matches!(b.scheme(), "data" | "javascript"))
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

/// How many times the parser may look at an open element. Each start tag
/// like `<div>` makes it look through the open elements, so a page nested
/// thousands deep takes time that grows with the square of its depth. Real
/// pages use a small fraction of this; a page that uses it all is read up to
/// that point, after about half a second.
const PARSE_BUDGET: u64 = 100_000_000;

/// Formatting elements (`<b>`, `<font>` and so on) whose `alt` and `title`
/// are kept; see [`Budgeted::process_token`].
const MAX_FORMATTING_ATTRS: usize = 200;

/// Formatting elements other than `<a>`, which the parser keeps in a list
/// it looks through for each new one.
const FORMATTING: &[&str] = &[
    "b", "big", "code", "em", "font", "i", "nobr", "s", "small", "strike", "strong", "tt", "u",
];

/// Parses an HTML document, leaving out the rest of it once the parser has
/// looked at `budget` open elements.
fn parse_document(body: &str, budget: u64) -> Html {
    // The tokenizer checks each attribute of a tag against the ones before
    // it, so a tag with a million attributes takes minutes. Stop before the
    // tag that would make that too much.
    let body = &body[..attributes_cut(body, ATTRIBUTE_BUDGET)];
    let work = Rc::new(Cell::new(0));
    let sink = CountingSink {
        inner: HtmlTreeSink::new(Html::new_document()),
        work: work.clone(),
    };
    let opts = ParseOpts::default();
    let builder = Budgeted {
        inner: TreeBuilder::new(sink, opts.tree_builder),
        work,
        budget,
        formatting_attrs: Cell::new(0),
    };
    let tokenizer = Tokenizer::new(builder, opts.tokenizer);
    let input = BufferQueue::default();
    input.push_back(StrTendril::from_slice(body));
    while !matches!(tokenizer.feed(&input), TokenizerResult::Done) {}
    tokenizer.end();
    tokenizer.sink.inner.sink.finish()
}

/// A node in scraper's tree.
type NodeId = <HtmlTreeSink as TreeSink>::Handle;

/// How many pairs of attributes in the same tag the tokenizer may compare;
/// see [`attributes_cut`]. One tag with 10,000 attributes is 50 million.
const ATTRIBUTE_BUDGET: u64 = 50_000_000;

/// Where to cut `html` so that its tags have at most `budget` pairs of
/// attributes (n * (n - 1) / 2 for a tag with n), counted as the tokenizer
/// would. Comments are skipped; text that only looks like tags (in a
/// script, say) counts too, which can only cut a page sooner.
fn attributes_cut(html: &str, budget: u64) -> usize {
    let b = html.as_bytes();
    let find = |from: usize, needle: &[u8]| {
        b[from.min(b.len())..]
            .windows(needle.len())
            .position(|w| w == needle)
            .map(|p| from + p)
    };
    let mut cost = 0u64;
    let mut i = 0;
    while let Some(start) = find(i, b"<") {
        let next = b.get(start + 1).copied().unwrap_or(0);
        if b[start..].starts_with(b"<!--") {
            i = find(start + 4, b"-->").map_or(b.len(), |e| e + 3);
            continue;
        }
        let name_at = if next == b'/' { start + 2 } else { start + 1 };
        if !b.get(name_at).is_some_and(u8::is_ascii_alphabetic) {
            // "<!", "<?" and a stray "<" have no attributes
            i = start + 1;
            continue;
        }
        let mut j = name_at;
        while j < b.len() && !matches!(b[j], b'>' | b'/') && !b[j].is_ascii_whitespace() {
            j += 1;
        }
        let mut attrs = 0u64;
        loop {
            while j < b.len() && (b[j] == b'/' || b[j].is_ascii_whitespace()) {
                j += 1;
            }
            if j >= b.len() || b[j] == b'>' {
                break;
            }
            attrs += 1;
            // the name (which may start with '=')
            j += 1;
            while j < b.len() && !matches!(b[j], b'>' | b'/' | b'=') && !b[j].is_ascii_whitespace()
            {
                j += 1;
            }
            while j < b.len() && b[j].is_ascii_whitespace() {
                j += 1;
            }
            if b.get(j) != Some(&b'=') {
                continue;
            }
            j += 1;
            while j < b.len() && b[j].is_ascii_whitespace() {
                j += 1;
            }
            match b.get(j) {
                Some(&q) if q == b'"' || q == b'\'' => {
                    j = find(j + 1, &[q]).map_or(b.len(), |e| e + 1);
                }
                _ => {
                    while j < b.len() && b[j] != b'>' && !b[j].is_ascii_whitespace() {
                        j += 1;
                    }
                }
            }
        }
        cost += attrs * attrs.saturating_sub(1) / 2;
        if cost > budget {
            return start;
        }
        i = j;
    }
    b.len()
}

/// Passes tokens on to the tree builder until it has used up its budget.
struct Budgeted {
    inner: TreeBuilder<NodeId, CountingSink>,
    work: Rc<Cell<u64>>,
    budget: u64,
    /// Formatting elements seen with an `alt` or `title`.
    formatting_attrs: Cell<usize>,
}

impl TokenSink for Budgeted {
    type Handle = NodeId;

    fn process_token(&self, token: Token, line_number: u64) -> TokenSinkResult<NodeId> {
        if self.work.get() >= self.budget && !matches!(token, Token::EOFToken) {
            return TokenSinkResult::Continue;
        }
        let token = match token {
            // The parser compares each new formatting element, attributes
            // and all, with the ones still in its list, and only drops a
            // copy once there are three alike. So a page of `<b id=1>`,
            // `<b id=2>` and so on takes time that grows with the square of
            // their number, which isn't counted as work. Only `alt` and
            // `title` are read from these elements, and only for the first
            // few of them, so the rest are alike.
            Token::TagToken(mut tag)
                if tag.kind == TagKind::StartTag && FORMATTING.contains(&&*tag.name) =>
            {
                tag.attrs
                    .retain(|a| matches!(&*a.name.local, "alt" | "title"));
                if !tag.attrs.is_empty() {
                    let n = self.formatting_attrs.get() + 1;
                    self.formatting_attrs.set(n);
                    if n > MAX_FORMATTING_ATTRS {
                        tag.attrs.clear();
                    }
                }
                Token::TagToken(tag)
            }
            token => token,
        };
        self.inner.process_token(token, line_number)
    }

    fn end(&self) {
        self.inner.end();
    }

    fn adjusted_current_node_present_but_not_in_html_namespace(&self) -> bool {
        self.inner
            .adjusted_current_node_present_but_not_in_html_namespace()
    }
}

/// scraper's tree sink, counting how often the parser looks at an element.
/// That's what it does for each open element when it checks the scope of a
/// tag, so the count is the work it has done.
struct CountingSink {
    inner: HtmlTreeSink,
    work: Rc<Cell<u64>>,
}

/// What creating an element counts for, next to looking at one.
const CREATE_WORK: u64 = 32;

impl CountingSink {
    fn count(&self) {
        self.add(1);
    }

    fn add(&self, n: u64) {
        self.work.set(self.work.get() + n);
    }
}

impl TreeSink for CountingSink {
    type Handle = <HtmlTreeSink as TreeSink>::Handle;
    type Output = Html;
    type ElemName<'a> = Ref<'a, QualName>;

    fn finish(self) -> Html {
        self.inner.finish()
    }
    fn parse_error(&self, msg: Cow<'static, str>) {
        self.inner.parse_error(msg);
    }
    fn get_document(&self) -> Self::Handle {
        self.inner.get_document()
    }
    fn elem_name<'a>(&'a self, target: &'a Self::Handle) -> Self::ElemName<'a> {
        self.count();
        self.inner.elem_name(target)
    }
    fn create_element(
        &self,
        name: QualName,
        attrs: Vec<Attribute>,
        flags: ElementFlags,
    ) -> Self::Handle {
        // The parser can create many elements for a bit of text, to reopen
        // the formatting elements (<b>, <i> ...) the text is in.
        self.add(CREATE_WORK);
        self.inner.create_element(name, attrs, flags)
    }
    fn create_comment(&self, text: StrTendril) -> Self::Handle {
        self.inner.create_comment(text)
    }
    fn create_pi(&self, target: StrTendril, data: StrTendril) -> Self::Handle {
        self.inner.create_pi(target, data)
    }
    fn append(&self, parent: &Self::Handle, child: NodeOrText<Self::Handle>) {
        self.inner.append(parent, child);
    }
    fn append_based_on_parent_node(
        &self,
        element: &Self::Handle,
        prev_element: &Self::Handle,
        child: NodeOrText<Self::Handle>,
    ) {
        self.inner
            .append_based_on_parent_node(element, prev_element, child);
    }
    fn append_doctype_to_document(
        &self,
        name: StrTendril,
        public_id: StrTendril,
        system_id: StrTendril,
    ) {
        self.inner
            .append_doctype_to_document(name, public_id, system_id);
    }
    fn mark_script_already_started(&self, node: &Self::Handle) {
        self.inner.mark_script_already_started(node);
    }
    fn pop(&self, node: &Self::Handle) {
        self.inner.pop(node);
    }
    fn get_template_contents(&self, target: &Self::Handle) -> Self::Handle {
        self.inner.get_template_contents(target)
    }
    fn same_node(&self, x: &Self::Handle, y: &Self::Handle) -> bool {
        self.count();
        self.inner.same_node(x, y)
    }
    fn set_quirks_mode(&self, mode: QuirksMode) {
        self.inner.set_quirks_mode(mode);
    }
    fn append_before_sibling(&self, sibling: &Self::Handle, new_node: NodeOrText<Self::Handle>) {
        self.inner.append_before_sibling(sibling, new_node);
    }
    fn add_attrs_if_missing(&self, target: &Self::Handle, attrs: Vec<Attribute>) {
        self.inner.add_attrs_if_missing(target, attrs);
    }
    fn associate_with_form(
        &self,
        target: &Self::Handle,
        form: &Self::Handle,
        nodes: (&Self::Handle, Option<&Self::Handle>),
    ) {
        self.inner.associate_with_form(target, form, nodes);
    }
    fn remove_from_parent(&self, target: &Self::Handle) {
        self.inner.remove_from_parent(target);
    }
    fn reparent_children(&self, node: &Self::Handle, new_parent: &Self::Handle) {
        self.inner.reparent_children(node, new_parent);
    }
    fn is_mathml_annotation_xml_integration_point(&self, handle: &Self::Handle) -> bool {
        self.inner
            .is_mathml_annotation_xml_integration_point(handle)
    }
    fn set_current_line(&self, line_number: u64) {
        self.inner.set_current_line(line_number);
    }
    fn allow_declarative_shadow_roots(&self, intended_parent: &Self::Handle) -> bool {
        self.inner.allow_declarative_shadow_roots(intended_parent)
    }
    fn attach_declarative_shadow(
        &self,
        location: &Self::Handle,
        template: &Self::Handle,
        attrs: &[Attribute],
    ) -> bool {
        self.inner
            .attach_declarative_shadow(location, template, attrs)
    }
    fn maybe_clone_an_option_into_selectedcontent(&self, option: &Self::Handle) {
        self.inner
            .maybe_clone_an_option_into_selectedcontent(option);
    }
}

/// Moves the text gathered so far into `page.text`.
fn flush(line: &mut String, page: &mut Page) {
    let t = line.trim();
    if !t.is_empty() {
        page.text.push(t.to_string());
    }
    line.clear();
}

enum Step<'a> {
    Open(ElementRef<'a>),
    Text(&'a str),
    Close { inline: bool },
}

/// Walks the tree in document order. Uses its own stack rather than
/// recursion, so a page nested many thousands of levels deep can't overflow
/// the thread's stack.
fn walk(root: ElementRef, base: &Url, attrs: bool, page: &mut Page, line: &mut String) {
    let mut stack = vec![Step::Open(root)];
    while let Some(step) = stack.pop() {
        let el = match step {
            Step::Open(el) => el,
            Step::Text(t) => {
                line.push_str(t);
                continue;
            }
            Step::Close { inline } => {
                if !inline {
                    flush(line, page);
                }
                continue;
            }
        };
        let name = el.value().name();
        let inline = INLINE_TAGS.contains(&name);
        if !inline {
            flush(line, page);
        }
        if SKIP_TAGS.contains(&name) {
            continue;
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

        // Text is added when its node is reached, so text nodes and child
        // elements go on the stack together, last child first.
        stack.push(Step::Close { inline });
        for child in el.children().rev() {
            if let Node::Text(t) = child.value() {
                stack.push(Step::Text(t));
            } else if let Some(child_el) = ElementRef::wrap(child) {
                stack.push(Step::Open(child_el));
            }
        }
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
        page.emails.extend(find_emails(&percent_decode(addr)));
        return;
    }
    if let Ok(mut url) = base.join(href)
        && matches!(url.scheme(), "http" | "https")
    {
        url.set_fragment(None);
        page.links.push(url);
    }
}

/// Decodes %xx escapes, as found in mailto: links.
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes
            .get(i + 1..i + 3)
            .filter(|h| bytes[i] == b'%' && h.iter().all(u8::is_ascii_hexdigit))
            .and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
        match hex {
            Some(b) => {
                out.push(b);
                i += 3;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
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
    fn decodes_by_header_meta_or_bom() {
        let latin1 = b"<meta charset='latin1'><p>gar\xe7on</p>";
        assert!(decode_html(latin1, "text/html").contains("garçon"));
        assert!(
            decode_html(b"<p>gar\xe7on</p>", "text/html; charset=\"iso-8859-1\"")
                .contains("garçon")
        );
        assert!(decode_html("<p>garçon</p>".as_bytes(), "text/html").contains("garçon"));
        let bom = b"\xef\xbb\xbf<meta charset=latin1><p>gar\xc3\xa7on</p>";
        assert!(decode_html(bom, "text/html; charset=latin1").contains("garçon"));
        assert!(decode_html(b"<meta charset=utf-16><p>x</p>", "").contains("<p>x</p>"));
    }

    #[test]
    fn undeclared_charset_falls_back_to_windows_1252() {
        let latin1 = b"<p>Gar\xe7on na\xefve \x93q\x94</p>";
        assert!(decode_html(latin1, "text/html").contains("Garçon naïve \u{201c}q\u{201d}"));
        // UTF-8 stays UTF-8, also when cut off in the middle of a character
        assert!(decode_html("<p>garçon</p>".as_bytes(), "text/html").contains("garçon"));
        let cut = "<p>garçon é".as_bytes();
        let text = decode_html(&cut[..cut.len() - 1], "");
        assert!(text.starts_with("<p>garçon "), "{text}");
        // a declared charset still wins
        assert!(decode_html(latin1, "text/html; charset=utf-8").contains('\u{fffd}'));
    }

    #[test]
    fn meta_charset_edge_cases() {
        // KOI8-R, so a charset that's read can be told apart from the
        // windows-1252 fallback: \xe7 is \u{413} in it, not \u{e7}.
        // A <meta> without a charset is skipped, the next one is used
        let body = b"<meta name=viewport content=x><meta charset=koi8-r><p>\xe7</p>";
        assert!(decode_html(body, "text/html").contains("<p>\u{413}</p>"));
        // an unknown label in the header falls back to the meta tag
        assert!(decode_html(body, "text/html; charset=nonsense").contains("<p>\u{413}</p>"));
        // http-equiv with a quoted charset and no closing '>'
        let body = b"<meta http-equiv=content-type content='text/html; charset=\"koi8-r\"' \xe7";
        assert!(decode_html(body, "").ends_with('\u{413}'));
        // charset without '=' or past the first 1024 bytes is ignored
        assert!(decode_html(b"<meta charset koi8-r>\xe7.", "").ends_with("\u{e7}."));
        let late = [&b" ".repeat(1024)[..], b"<meta charset=koi8-r>\xe7."].concat();
        assert!(decode_html(&late, "").ends_with("\u{e7}."));
    }

    #[test]
    fn unusable_base_href_falls_back_to_the_page_url() {
        let html = r#"<head><base href="http://[bad"></head><a href="a.html">a</a>"#;
        let page = parse_html(html, &url(), false);
        assert_eq!(page.links[0].as_str(), "http://example.test/dir/a.html");
    }

    #[test]
    fn deeply_nested_page_does_not_overflow_the_stack() {
        let html = format!("{}deep words<a href=\"/x\">x</a>", "<span>".repeat(100_000));
        let page = parse_html(&html, &url(), false);
        assert_eq!(page.text, ["deep wordsx"]);
        assert_eq!(page.links[0].as_str(), "http://example.test/x");
    }

    #[test]
    fn parsing_stops_when_the_budget_is_spent() {
        // each <div> looks through all the open elements
        let html = format!("<p>first</p>{}<p>last</p>", "<div>".repeat(2_000));
        let all = parse_document(&html, PARSE_BUDGET);
        assert!(all.root_element().text().any(|t| t == "last"));
        let part = parse_document(&html, 100_000);
        let text: Vec<&str> = part.root_element().text().collect();
        assert_eq!(text, ["first"]);
    }

    #[test]
    fn deeply_nested_divs_are_cut_short() {
        // 100,000 levels took minutes; the budget stops it after a part
        let html = format!("<p>start</p>{}end", "<div>".repeat(100_000));
        let page = parse_html(&html, &url(), false);
        assert_eq!(page.text, ["start"]);
    }

    #[test]
    fn formatting_elements_keep_alt_and_title_only_for_the_first_few() {
        let html: String = (0..MAX_FORMATTING_ATTRS + 5)
            .map(|i| format!("<b title=t{i} id=x{i}>w</b>"))
            .collect();
        let page = parse_html(&html, &url(), true);
        let titles: Vec<&String> = page.text.iter().filter(|t| t.starts_with('t')).collect();
        assert_eq!(titles.len(), MAX_FORMATTING_ATTRS);
        assert_eq!(titles[0], "t0");
        // links in <a> are always kept
        let html: String = (0..1000).map(|i| format!("<a href=/{i}>w</a>")).collect();
        assert_eq!(parse_html(&html, &url(), false).links.len(), 1000);
    }

    #[test]
    fn tags_with_too_many_attributes_are_cut() {
        let attrs = |n: usize| (0..n).map(|i| format!(" a{i}=x")).collect::<String>();
        let html = format!("<p{}>one</p><p{}>two</p>", attrs(10), attrs(100));
        assert_eq!(attributes_cut(&html, 1_000_000), html.len());
        // 45 pairs in the first tag, 4,950 in the second
        assert_eq!(attributes_cut(&html, 100), html.find("</p>").unwrap() + 4);
        // quoted values, comments and end tags
        let html = r#"<p a="x y>z" b='>' c=d e>t</p><!-- <p f g h> --></p i j>"#;
        // 6 pairs in the first tag, 1 in the last; the comment doesn't count
        assert_eq!(attributes_cut(html, 7), html.len());
        assert_eq!(attributes_cut(html, 5), 0);
        assert_eq!(attributes_cut(html, 6), html.rfind("</p").unwrap());
        // a page of one tag with a million attributes is read up to it
        let html = format!("<p>before</p><p{}>after", attrs(1_000_000));
        let page = parse_html(&html, &url(), false);
        assert_eq!(page.text, ["before"]);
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
    fn javascript_and_data_base_href_are_ignored() {
        for base in ["javascript:void(0)", "data:text/html,x", " JavaScript:x"] {
            let html = format!(r#"<head><base href="{base}"></head><a href="a.html">a</a>"#);
            let links: Vec<_> = parse_html(&html, &url(), false).links;
            assert_eq!(links.len(), 1, "{base}");
            assert_eq!(
                links[0].as_str(),
                "http://example.test/dir/a.html",
                "{base}"
            );
        }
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
    fn mailto_is_percent_decoded() {
        let html = r#"<a href="mailto:%20info@example.test">a</a>
            <a href="MAILTO:john%40example.test,%3Cjane@example.test%3E?cc=x@example.test">b</a>
            <a href="mailto:%+fbob@example.test%">c</a>"#;
        let page = parse_html(html, &url(), false);
        assert_eq!(
            page.emails,
            [
                // not an escape, so kept as written
                "%+fbob@example.test",
                "info@example.test",
                "jane@example.test",
                "john@example.test"
            ]
        );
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
