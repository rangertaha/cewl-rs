use std::io::Write;

use serde::Serialize;

use crate::crawl::{CrawlResult, sorted_words};

#[derive(Serialize)]
struct JsonWord<'a> {
    word: &'a str,
    count: usize,
}

#[derive(Serialize)]
struct JsonOutput<'a> {
    pages: usize,
    words: Vec<JsonWord<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    emails: Option<Vec<&'a str>>,
}

pub fn write_words(
    out: &mut impl Write,
    result: &CrawlResult,
    counts: bool,
) -> std::io::Result<()> {
    for (word, count) in sorted_words(&result.words) {
        if counts {
            writeln!(out, "{word}, {count}")?;
        } else {
            writeln!(out, "{word}")?;
        }
    }
    Ok(())
}

pub fn write_emails(out: &mut impl Write, result: &CrawlResult) -> std::io::Result<()> {
    for email in &result.emails {
        writeln!(out, "{email}")?;
    }
    Ok(())
}

pub fn write_json(out: &mut impl Write, result: &CrawlResult, emails: bool) -> std::io::Result<()> {
    let doc = JsonOutput {
        pages: result.pages.len(),
        words: sorted_words(&result.words)
            .into_iter()
            .map(|(word, count)| JsonWord { word, count })
            .collect(),
        emails: emails.then(|| result.emails.iter().map(String::as_str).collect()),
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
        write_json(&mut buf, &result(), true).unwrap();
        let v: serde_json::Value = serde_json::from_slice(&buf).unwrap();
        assert_eq!(v["words"][0]["word"], "alpha");
        assert_eq!(v["words"][0]["count"], 3);
        assert_eq!(v["emails"][0], "a@b.test");

        let mut buf = Vec::new();
        write_json(&mut buf, &result(), false).unwrap();
        let v: serde_json::Value = serde_json::from_slice(&buf).unwrap();
        assert!(v.get("emails").is_none());
    }

    /// A writer that fails after `room` bytes, like a full disk.
    struct Full {
        room: usize,
    }

    impl Write for Full {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            if self.room == 0 {
                return Err(std::io::Error::from(std::io::ErrorKind::StorageFull));
            }
            let n = buf.len().min(self.room);
            self.room -= n;
            Ok(n)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn write_errors_are_returned() {
        let r = result();
        for room in [0, 3] {
            let kind = |e: std::io::Error| e.kind();
            assert_eq!(
                write_words(&mut Full { room }, &r, false).map_err(kind),
                Err(std::io::ErrorKind::StorageFull)
            );
            assert_eq!(
                write_words(&mut Full { room }, &r, true).map_err(kind),
                Err(std::io::ErrorKind::StorageFull)
            );
            assert_eq!(
                write_emails(&mut Full { room }, &r).map_err(kind),
                Err(std::io::ErrorKind::StorageFull)
            );
            assert!(write_json(&mut Full { room }, &r, true).is_err());
        }
        // the JSON itself fits, the final newline doesn't
        let mut buf = Vec::new();
        write_json(&mut buf, &r, false).unwrap();
        let room = buf.len() - 1;
        assert!(write_json(&mut Full { room }, &r, false).is_err());
    }
}
