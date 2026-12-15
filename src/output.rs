use std::collections::BTreeSet;
use std::io::Write;

use serde::Serialize;

use crate::crawl::{CrawlResult, sorted_words};

#[derive(Serialize)]
struct JsonWord<'a> {
    word: &'a str,
    count: usize,
}

#[derive(Serialize)]
struct JsonGroup<'a> {
    group: &'a str,
    count: usize,
}

#[derive(Serialize)]
struct JsonOutput<'a> {
    pages: usize,
    words: Vec<JsonWord<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    groups: Option<Vec<JsonGroup<'a>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    emails: Option<Vec<&'a str>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    metadata: Option<Vec<&'a str>>,
}

/// Writes the words, then any word groups (-g), as CeWL does.
pub fn write_words(
    out: &mut impl Write,
    result: &CrawlResult,
    counts: bool,
) -> std::io::Result<()> {
    let groups = sorted_words(&result.groups);
    for (word, count) in sorted_words(&result.words).into_iter().chain(groups) {
        if counts {
            writeln!(out, "{word}, {count}")?;
        } else {
            writeln!(out, "{word}")?;
        }
    }
    Ok(())
}

pub fn write_emails(out: &mut impl Write, result: &CrawlResult) -> std::io::Result<()> {
    write_lines(out, &result.emails)
}

/// Writes the names from document metadata (-a), sorted, as CeWL does.
pub fn write_meta(out: &mut impl Write, result: &CrawlResult) -> std::io::Result<()> {
    write_lines(out, &result.meta)
}

fn write_lines(out: &mut impl Write, lines: &BTreeSet<String>) -> std::io::Result<()> {
    for line in lines {
        writeln!(out, "{line}")?;
    }
    Ok(())
}

pub fn write_json(
    out: &mut impl Write,
    result: &CrawlResult,
    groups: bool,
    emails: bool,
    meta: bool,
) -> std::io::Result<()> {
    let doc = JsonOutput {
        pages: result.pages.len(),
        words: sorted_words(&result.words)
            .into_iter()
            .map(|(word, count)| JsonWord { word, count })
            .collect(),
        groups: groups.then(|| {
            sorted_words(&result.groups)
                .into_iter()
                .map(|(group, count)| JsonGroup { group, count })
                .collect()
        }),
        emails: emails.then(|| result.emails.iter().map(String::as_str).collect()),
        metadata: meta.then(|| result.meta.iter().map(String::as_str).collect()),
    };
    serde_json::to_writer_pretty(&mut *out, &doc)?;
    writeln!(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result() -> CrawlResult {
        let mut r = CrawlResult::default();
        r.words.insert("beta".into(), 1);
        r.words.insert("alpha".into(), 3);
        r.emails.insert("a@b.test".into());
        r
    }

    #[test]
    fn plain_and_counts() {
        let mut buf = Vec::new();
        write_words(&mut buf, &result(), false).unwrap();
        assert_eq!(String::from_utf8(buf).unwrap(), "alpha\nbeta\n");
        let mut buf = Vec::new();
        write_words(&mut buf, &result(), true).unwrap();
        assert_eq!(String::from_utf8(buf).unwrap(), "alpha, 3\nbeta, 1\n");
    }

    #[test]
    fn json() {
        let mut buf = Vec::new();
        write_json(&mut buf, &result(), false, true, false).unwrap();
        let v: serde_json::Value = serde_json::from_slice(&buf).unwrap();
        assert_eq!(v["words"][0]["word"], "alpha");
        assert_eq!(v["words"][0]["count"], 3);
        assert_eq!(v["emails"][0], "a@b.test");

        let mut buf = Vec::new();
        write_json(&mut buf, &result(), false, false, false).unwrap();
        let v: serde_json::Value = serde_json::from_slice(&buf).unwrap();
        assert!(v.get("emails").is_none());
    }

    #[test]
    fn groups_follow_the_words() {
        let mut r = result();
        r.groups.insert("beta alpha".into(), 1);
        r.groups.insert("alpha beta".into(), 2);
        let mut buf = Vec::new();
        write_words(&mut buf, &r, true).unwrap();
        assert_eq!(
            String::from_utf8(buf).unwrap(),
            "alpha, 3\nbeta, 1\nalpha beta, 2\nbeta alpha, 1\n"
        );

        let mut buf = Vec::new();
        write_json(&mut buf, &r, true, false, false).unwrap();
        let v: serde_json::Value = serde_json::from_slice(&buf).unwrap();
        assert_eq!(v["groups"][0]["group"], "alpha beta");
        assert_eq!(v["groups"][0]["count"], 2);
        assert_eq!(v["groups"][1]["group"], "beta alpha");
        // with -g but no groups found, the list is there and empty
        let mut buf = Vec::new();
        write_json(&mut buf, &result(), true, false, false).unwrap();
        let v: serde_json::Value = serde_json::from_slice(&buf).unwrap();
        assert_eq!(v["groups"], serde_json::json!([]));
    }

    #[test]
    fn meta_is_sorted_and_in_json() {
        let mut r = result();
        r.meta.insert("Zed Author".into());
        r.meta.insert("Ann Author".into());
        let mut buf = Vec::new();
        write_meta(&mut buf, &r).unwrap();
        assert_eq!(String::from_utf8(buf).unwrap(), "Ann Author\nZed Author\n");

        let mut buf = Vec::new();
        write_json(&mut buf, &r, false, false, true).unwrap();
        let v: serde_json::Value = serde_json::from_slice(&buf).unwrap();
        assert_eq!(
            v["metadata"],
            serde_json::json!(["Ann Author", "Zed Author"])
        );
        let mut buf = Vec::new();
        write_json(&mut buf, &r, false, false, false).unwrap();
        let v: serde_json::Value = serde_json::from_slice(&buf).unwrap();
        assert!(v.get("metadata").is_none());
    }

    #[test]
    fn write_errors_are_returned() {
        use std::io::ErrorKind::WriteZero;
        let r = result();
        // writing to a fixed-size buffer fails once it is full, like a full disk
        for room in [0, 3] {
            let mut buf = vec![0u8; room];
            let err = write_words(&mut &mut buf[..], &r, false).unwrap_err();
            assert_eq!(err.kind(), WriteZero);
            let err = write_words(&mut &mut buf[..], &r, true).unwrap_err();
            assert_eq!(err.kind(), WriteZero);
            let err = write_emails(&mut &mut buf[..], &r).unwrap_err();
            assert_eq!(err.kind(), WriteZero);
            let err = write_json(&mut &mut buf[..], &r, false, true, false).unwrap_err();
            assert_eq!(err.kind(), WriteZero);
        }
        // the JSON itself fits, the final newline doesn't
        let mut json = Vec::new();
        write_json(&mut json, &r, false, false, false).unwrap();
        let mut buf = vec![0u8; json.len() - 1];
        let err = write_json(&mut &mut buf[..], &r, false, false, false).unwrap_err();
        assert_eq!(err.kind(), WriteZero);
        let mut buf = vec![0u8; json.len()];
        write_json(&mut &mut buf[..], &r, false, false, false).unwrap();
        assert_eq!(buf, json);
    }
}
