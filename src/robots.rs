//! Minimal robots.txt support following RFC 9309: user-agent groups,
//! allow/disallow rules, `*` wildcards and `$` anchors.

#[derive(Debug, Clone)]
struct Rule {
    allow: bool,
    pattern: String,
}

#[derive(Debug, Clone, Default)]
pub struct Robots {
    rules: Vec<Rule>,
}

#[derive(Default)]
struct Group {
    agents: Vec<String>,
    rules: Vec<Rule>,
}

impl Robots {
    pub fn allow_all() -> Self {
        Self::default()
    }

    pub fn disallow_all() -> Self {
        Self {
            rules: vec![Rule {
                allow: false,
                pattern: "/".into(),
            }],
        }
    }

    /// Parses robots.txt and keeps the rules that apply to `user_agent`.
    pub fn parse(text: &str, user_agent: &str) -> Self {
        let mut groups: Vec<Group> = Vec::new();
        let mut in_agent_lines = false;

        // RFC 9309 allows CR, LF or CRLF line endings; a UTF-8 byte order
        // mark at the start is ignored.
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        for line in text.split(['\r', '\n']) {
            let line = line.split('#').next().unwrap_or_default().trim();
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            let key = key.trim().to_ascii_lowercase();
            let value = value.trim();
            match key.as_str() {
                "user-agent" => {
                    if !in_agent_lines {
                        groups.push(Group::default());
                        in_agent_lines = true;
                    }
                    if let Some(g) = groups.last_mut() {
                        g.agents.push(value.to_ascii_lowercase());
                    }
                }
                "allow" | "disallow" => {
                    in_agent_lines = false;
                    if value.is_empty() {
                        continue;
                    }
                    if let Some(g) = groups.last_mut() {
                        g.rules.push(Rule {
                            allow: key == "allow",
                            pattern: normalize(value),
                        });
                    }
                }
                // Other records (crawl-delay, sitemap, ...) are ignored and
                // don't end a run of user-agent lines (RFC 9309, 2.2.4).
                _ => {}
            }
        }

        let token = product_token(user_agent);
        let has_specific = groups.iter().any(|g| g.agents.contains(&token));
        let wanted = if has_specific { token.as_str() } else { "*" };
        let rules = groups
            .iter()
            .filter(|g| g.agents.iter().any(|a| a == wanted))
            .flat_map(|g| g.rules.iter().cloned())
            .collect();
        Self { rules }
    }

    /// Checks a path (with query) against the rules. The longest match wins,
    /// and allow wins a tie.
    pub fn allowed(&self, path: &str) -> bool {
        let path = normalize(path);
        let mut best: Option<(usize, bool)> = None;
        for rule in &self.rules {
            if pattern_matches(&rule.pattern, &path) {
                let len = rule.pattern.len();
                match best {
                    Some((l, allow)) if l > len || (l == len && allow) => {}
                    _ => best = Some((len, rule.allow)),
                }
            }
        }
        best.is_none_or(|(_, allow)| allow)
    }
}

/// "Mozilla/5.0 (compatible; MyBot/1.0)" style strings are reduced to their
/// first product name, lowercased.
fn product_token(user_agent: &str) -> String {
    user_agent
        .split(['/', ' '])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase()
}

/// Percent-encodes non-ASCII bytes, uppercases existing %xx escapes and
/// decodes the escapes of unreserved characters, so `/café`, `/caf%c3%a9` and
/// `/caf%C3%A9` compare equal, and so do `/~a` and `/%7Ea` (RFC 9309, 2.2.2).
fn normalize(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        let escaped = (b == b'%')
            .then(|| std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok())
            .flatten()
            .filter(|h| h.bytes().all(|c| c.is_ascii_hexdigit()))
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        if b >= 0x80 {
            out.push_str(&format!("%{b:02X}"));
        } else if let Some(c) = escaped {
            if c.is_ascii_alphanumeric() || b"-._~".contains(&c) {
                out.push(c as char);
            } else {
                out.push_str(&format!("%{c:02X}"));
            }
            i += 2;
        } else {
            out.push(b as char);
        }
        i += 1;
    }
    out
}

fn pattern_matches(pattern: &str, path: &str) -> bool {
    let (pattern, anchored) = match pattern.strip_suffix('$') {
        Some(p) => (p, true),
        None => (pattern, false),
    };
    let parts: Vec<&str> = pattern.split('*').collect();
    let mut pos = 0;
    for (i, part) in parts.iter().enumerate() {
        if i == 0 {
            if !path.starts_with(part) {
                return false;
            }
            pos = part.len();
        } else if i == parts.len() - 1 && anchored {
            return path.len() - pos >= part.len() && path.ends_with(part);
        } else {
            match path[pos..].find(part) {
                Some(idx) => pos += idx + part.len(),
                None => return false,
            }
        }
    }
    !anchored || pos == path.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    const TXT: &str = "
# comment
User-agent: *
Disallow: /private/
Disallow: /*.pdf$
Allow: /private/open

User-agent: otherbot
Disallow: /
";

    #[test]
    fn wildcard_group() {
        let r = Robots::parse(TXT, "cewl-rs/0.1.0");
        assert!(r.allowed("/"));
        assert!(r.allowed("/public/page.html"));
        assert!(!r.allowed("/private/secret.html"));
        assert!(r.allowed("/private/open.html"));
        assert!(!r.allowed("/files/doc.pdf"));
        assert!(r.allowed("/files/doc.pdf?x=1"));
    }

    #[test]
    fn specific_group_replaces_wildcard() {
        let r = Robots::parse(TXT, "OtherBot/2.0");
        assert!(!r.allowed("/"));
        assert!(!r.allowed("/public"));
    }

    #[test]
    fn grouped_agents_share_rules() {
        let txt = "User-agent: a\nUser-agent: cewl-rs\nDisallow: /x\n";
        let r = Robots::parse(txt, "cewl-rs/0.1.0");
        assert!(!r.allowed("/x/y"));
        assert!(r.allowed("/y"));
    }

    #[test]
    fn other_records_dont_split_a_group() {
        let txt = "User-agent: cewl-rs\nCrawl-delay: 5\nSitemap: /s.xml\nUser-agent: other\nDisallow: /\n";
        let r = Robots::parse(txt, "cewl-rs/0.1.0");
        assert!(!r.allowed("/"));
    }

    #[test]
    fn percent_encoding_is_normalized() {
        let r = Robots::parse("User-agent: *\nDisallow: /café\nDisallow: /a%3cb\n", "x");
        assert!(!r.allowed("/caf%C3%A9"));
        assert!(!r.allowed("/caf%c3%a9/x"));
        assert!(!r.allowed("/a%3Cb"));
        assert!(r.allowed("/cafe"));
    }

    #[test]
    fn escaped_unreserved_characters_are_decoded() {
        let r = Robots::parse(
            "User-agent: *\nDisallow: /private/\nDisallow: /%7Ejoe\nDisallow: /a%2fb\n",
            "x",
        );
        // the server sees /%70rivate/ as /private/
        assert!(!r.allowed("/%70rivate/x"));
        assert!(!r.allowed("/%70%72ivate/"));
        assert!(!r.allowed("/~joe/x"));
        assert!(!r.allowed("/%7ejoe"));
        // reserved characters stay escaped: /a%2Fb is not /a/b
        assert!(!r.allowed("/a%2Fb"));
        assert!(r.allowed("/a/b"));
        assert!(r.allowed("/%2Aprivate/"));
    }

    #[test]
    fn byte_order_mark_and_line_endings() {
        let bom = Robots::parse("\u{feff}User-agent: *\nDisallow: /private\n", "x");
        assert!(!bom.allowed("/private/a"));
        let cr = Robots::parse("User-agent: *\rDisallow: /a\rDisallow: /b\r", "x");
        assert!(!cr.allowed("/a") && !cr.allowed("/b"));
        let crlf = Robots::parse("User-agent: *\r\nDisallow: /a\r\n", "x");
        assert!(!crlf.allowed("/a") && crlf.allowed("/c"));
    }

    #[test]
    fn longest_match_wins_and_allow_wins_ties() {
        let r = Robots::parse(
            "User-agent: *\nDisallow: /page\nAllow: /page\nDisallow: /a\nAllow: /a/b\nDisallow: /a/b/c\n",
            "x",
        );
        assert!(r.allowed("/page"));
        assert!(!r.allowed("/a/x"));
        assert!(r.allowed("/a/b/x"));
        assert!(!r.allowed("/a/b/c/x"));
    }

    #[test]
    fn rule_order_does_not_matter() {
        for txt in [
            "User-agent: *\nDisallow: /a/b\nAllow: /a\n",
            "User-agent: *\nAllow: /a\nDisallow: /a/b\n",
        ] {
            let r = Robots::parse(txt, "x");
            assert!(!r.allowed("/a/b/c"), "{txt}");
            assert!(r.allowed("/a/c"), "{txt}");
        }
        for txt in [
            "User-agent: *\nAllow: /p\nDisallow: /p\n",
            "User-agent: *\nDisallow: /p\nAllow: /p\n",
        ] {
            assert!(Robots::parse(txt, "x").allowed("/p"), "{txt}");
        }
    }

    #[test]
    fn user_agent_match_ignores_case_and_version() {
        let txt = "User-agent: *\nDisallow: /all\n\nUser-agent: MyBot\nDisallow: /mine\n";
        let r = Robots::parse(txt, "mybot/2.0 (+https://x.test)");
        assert!(!r.allowed("/mine") && r.allowed("/all"));
        // rules before any user-agent line belong to no group
        let r = Robots::parse("Disallow: /\nUser-agent: *\nDisallow: /x\n", "x");
        assert!(r.allowed("/") && !r.allowed("/x"));
    }

    #[test]
    fn empty_disallow_allows_everything() {
        let r = Robots::parse("User-agent: *\nDisallow:\n", "x");
        assert!(r.allowed("/anything"));
    }

    #[test]
    fn patterns() {
        assert!(pattern_matches("/a*c", "/abc"));
        assert!(pattern_matches("/a*c", "/abcd"));
        assert!(!pattern_matches("/a*c$", "/abcd"));
        assert!(pattern_matches("/a*c$", "/abcc"));
        assert!(pattern_matches("/", "/anything"));
        assert!(pattern_matches("*", "/anything"));
        assert!(!pattern_matches("/exact$", "/exact/more"));
        assert!(pattern_matches("/exact$", "/exact"));
        assert!(pattern_matches("/a*b*c", "/a-b-c-d"));
        assert!(!pattern_matches("/a*b*c", "/a-c-b"));
        assert!(!pattern_matches("/a*b*c$", "/a-b-c-d"));
    }

    #[test]
    fn disallow_all() {
        assert!(!Robots::disallow_all().allowed("/"));
        assert!(Robots::allow_all().allowed("/"));
    }
}
