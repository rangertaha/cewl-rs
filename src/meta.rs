//! Author names from the metadata of PDF and Office documents, like CeWL's
//! `-a`. CeWL runs exiftool on each document; this reads the same fields
//! directly:
//!
//! * PDF: `/Author` and `/Creator` from the document info dictionary (also
//!   in a compressed object stream), every other literal `/Author`, and the
//!   XMP `pdf:Author`, `xap:Author`, `xap:creator` and `dc:creator`
//! * Office 2007 and later (docx, xlsx, pptx, ...): `dc:creator` and
//!   `cp:lastModifiedBy` from `docProps/core.xml`
//! * Office 97-2003 (doc, xls, ppt): the author and last author from the
//!   SummaryInformation property set
//!
//! Every reader is bounded and returns what it found so far on bad input.

use std::io::{Cursor, Read};

use regex::Regex;
use url::Url;

/// Only this much of a document is read.
pub const MAX_DOC_BYTES: usize = 20 * 1024 * 1024;
/// Longest name kept, in bytes.
const MAX_NAME: usize = 1024;
/// Most bytes read from one XML part or property stream.
const MAX_PART: u64 = 1024 * 1024;
/// Most compressed PDF streams looked at, and their total inflated size.
const MAX_STREAMS: usize = 256;
const MAX_INFLATED: u64 = 16 * 1024 * 1024;

/// Whether a link looks like a document to read metadata from: by its
/// extension, as CeWL decides, or by its content type.
pub fn is_document(url: &Url, content_type: &str) -> bool {
    let ext = url
        .path_segments()
        .and_then(|mut s| s.next_back())
        .and_then(|name| name.rsplit_once('.'))
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .unwrap_or_default();
    let office = ["doc", "dot", "ppt", "pot", "xls", "xlt", "pps"];
    let by_ext = office.contains(&ext.as_str())
        || ext
            .strip_suffix(['x', 'm'])
            .is_some_and(|base| office.contains(&base))
        || matches!(ext.as_str(), "pdf" | "ppam" | "xlsb" | "xlam");
    let ct = content_type.split(';').next().unwrap_or("").trim();
    by_ext
        || ct == "application/pdf"
        || ct == "application/msword"
        || ct == "application/vnd.ms-excel"
        || ct == "application/vnd.ms-powerpoint"
        || ct.starts_with("application/vnd.openxmlformats-officedocument.")
}

/// The names in a document's metadata, in the order found. The format is
/// told by the first bytes, not the URL.
pub fn extract(bytes: &[u8]) -> Vec<String> {
    let mut names = if bytes.starts_with(b"%PDF") {
        pdf(bytes)
    } else if bytes.starts_with(b"PK\x03\x04") {
        ooxml(bytes)
    } else if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]) {
        ole(bytes)
    } else {
        Vec::new()
    };
    let mut seen = std::collections::HashSet::new();
    names.retain(|n| !n.is_empty() && seen.insert(n.clone()));
    names
}

fn clean(s: &str) -> String {
    let s = s.trim_matches(|c: char| c.is_whitespace() || c == '\0');
    let mut end = s.len().min(MAX_NAME);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
}

// ---- PDF ----

fn pdf(bytes: &[u8]) -> Vec<String> {
    let mut names = Vec::new();
    // With /Encrypt the info strings are encrypted, so they'd only be noise.
    let encrypted = find(bytes, b"/Encrypt").is_some();
    let streams = inflate_streams(bytes);
    if !encrypted {
        // The document info dictionary, where exiftool finds Author and
        // Creator, then every literal /Author in the file, as CeWL also
        // scans for.
        if let Some(info) = info_dict(bytes, &streams) {
            for key in [&b"/Author"[..], b"/Creator"] {
                if let Some(s) = info_value(info, key, bytes, &streams) {
                    names.push(clean(&s));
                }
            }
        }
        let mut from = 0;
        while let Some(i) = find(&bytes[from..], b"/Author") {
            let after = from + i + b"/Author".len();
            from = after;
            // /Author, not /AuthorX
            if bytes.get(after).is_some_and(|&b| is_name_char(b)) {
                continue;
            }
            let (s, used) = pdf_string_at(&bytes[after..]);
            if let Some(s) = s {
                names.push(clean(&s));
            }
            // Go on after the string, so no byte is read twice, however
            // many /Author keys there are.
            from = after + used;
        }
    }
    xmp(&String::from_utf8_lossy(bytes), &mut names);
    for s in streams.iter().filter(|s| s.metadata) {
        xmp(&String::from_utf8_lossy(&s.data), &mut names);
    }
    names
}

/// An inflated object stream (with where its objects start) or XMP
/// metadata stream.
struct Inflated {
    metadata: bool,
    first: usize,
    data: Vec<u8>,
}

fn inflate_streams(bytes: &[u8]) -> Vec<Inflated> {
    let mut out = Vec::new();
    let mut total = 0u64;
    for (dict, data) in flate_streams(bytes).take(MAX_STREAMS) {
        if total >= MAX_INFLATED {
            break;
        }
        let mut buf = Vec::new();
        let limit = (MAX_INFLATED - total).min(4 * 1024 * 1024);
        let _ = flate2::read::ZlibDecoder::new(data)
            .take(limit)
            .read_to_end(&mut buf);
        total += buf.len() as u64;
        let first = dict_int(dict, b"/First").unwrap_or(0) as usize;
        out.push(Inflated {
            metadata: find(dict, b"/Metadata").is_some(),
            first,
            data: buf,
        });
    }
    out
}

/// The integer after a key in a dictionary, e.g. /First 12.
fn dict_int(dict: &[u8], key: &[u8]) -> Option<u64> {
    let at = find(dict, key)? + key.len();
    let rest = &dict[at..];
    let start = rest.iter().position(|b| !b.is_ascii_whitespace())?;
    let len = rest[start..]
        .iter()
        .take_while(|b| b.is_ascii_digit())
        .count();
    std::str::from_utf8(&rest[start..start + len])
        .ok()?
        .parse()
        .ok()
}

/// A reference "N G R" at the start of `bytes`, after whitespace.
fn reference(bytes: &[u8]) -> Option<(u32, u32)> {
    let text = String::from_utf8_lossy(&bytes[..bytes.len().min(40)]).into_owned();
    let mut parts = text.split_ascii_whitespace();
    let num = parts.next()?.parse().ok()?;
    let generation = parts.next()?.parse().ok()?;
    let r = parts.next()?;
    (r == "R" || r.starts_with("R/") || r.starts_with("R>")).then_some((num, generation))
}

/// The body of object N G: from an "N G obj" in the file (the last one, for
/// incremental updates), else from an object stream.
fn object<'a>(
    bytes: &'a [u8],
    streams: &'a [Inflated],
    num: u32,
    generation: u32,
) -> Option<&'a [u8]> {
    let head = format!("{num} {generation} obj");
    let mut found = None;
    let mut from = 0;
    while let Some(i) = find(&bytes[from..], head.as_bytes()) {
        let at = from + i;
        from = at + head.len();
        // 12 0 obj, not 112 0 obj
        if at == 0 || !bytes[at - 1].is_ascii_digit() {
            found = Some(from);
        }
    }
    if let Some(start) = found {
        let body = &bytes[start..bytes.len().min(start + 64 * 1024)];
        let end = find(body, b"endobj").unwrap_or(body.len());
        return Some(&body[..end]);
    }
    // an object stream starts with "num offset" pairs, offsets from /First
    for s in streams.iter().filter(|s| !s.metadata) {
        let header = s.data.get(..s.first)?;
        let nums: Vec<usize> = String::from_utf8_lossy(header)
            .split_ascii_whitespace()
            .map_while(|n| n.parse().ok())
            .collect();
        for (k, pair) in nums.as_chunks::<2>().0.iter().enumerate() {
            if pair[0] == num as usize {
                let start = s.first.checked_add(pair[1])?;
                let end = nums
                    .as_chunks::<2>()
                    .0
                    .get(k + 1)
                    .and_then(|next| s.first.checked_add(next[1]))
                    .unwrap_or(s.data.len());
                return s.data.get(start..end.max(start).min(s.data.len()));
            }
        }
    }
    None
}

/// The document info dictionary the trailer points to with /Info N G R.
fn info_dict<'a>(bytes: &'a [u8], streams: &'a [Inflated]) -> Option<&'a [u8]> {
    let at = rfind(bytes, b"/Info")? + b"/Info".len();
    let (num, generation) = reference(&bytes[at..])?;
    object(bytes, streams, num, generation)
}

/// A string value of the info dictionary, also through a reference.
fn info_value(info: &[u8], key: &[u8], bytes: &[u8], streams: &[Inflated]) -> Option<String> {
    let mut from = 0;
    while let Some(i) = find(&info[from..], key) {
        let after = from + i + key.len();
        from = after;
        if info.get(after).is_some_and(|&b| is_name_char(b)) {
            continue;
        }
        let rest = &info[after..];
        if let Some(s) = pdf_string(rest) {
            return Some(s);
        }
        let (num, generation) = reference(rest)?;
        return pdf_string(object(bytes, streams, num, generation)?);
    }
    None
}

fn is_name_char(b: u8) -> bool {
    !(b.is_ascii_whitespace() || b"()<>[]{}/%".contains(&b))
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// A PDF literal `(...)` or hex `<...>` string right after a key.
fn pdf_string(bytes: &[u8]) -> Option<String> {
    pdf_string_at(bytes).0
}

/// Like [`pdf_string`], and how many bytes were read, also when there was
/// no string (0 if there is none to read).
fn pdf_string_at(bytes: &[u8]) -> (Option<String>, usize) {
    let Some(start) = bytes.iter().position(|b| !b.is_ascii_whitespace()) else {
        return (None, 0);
    };
    let (raw, used) = match bytes[start] {
        b'(' => literal_at(&bytes[start + 1..]),
        b'<' if bytes.get(start + 1) != Some(&b'<') => hex_at(&bytes[start + 1..]),
        _ => return (None, 0),
    };
    (raw.map(|r| decode_pdf_text(&r)), start + 1 + used)
}

#[cfg(test)]
fn literal(bytes: &[u8]) -> Option<Vec<u8>> {
    literal_at(bytes).0
}

/// A literal string up to its closing parenthesis, and how many bytes were
/// read.
fn literal_at(bytes: &[u8]) -> (Option<Vec<u8>>, usize) {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut i = 0;
    while i < bytes.len() {
        // a name this long is cut by clean(), so stop reading
        if out.len() >= MAX_NAME * 2 {
            return (Some(out), i);
        }
        let b = bytes[i];
        i += 1;
        match b {
            b'\\' => {
                let Some(&e) = bytes.get(i) else { break };
                i += 1;
                match e {
                    b'n' => out.push(b'\n'),
                    b'r' => out.push(b'\r'),
                    b't' => out.push(b'\t'),
                    b'b' => out.push(8),
                    b'f' => out.push(12),
                    b'0'..=b'7' => {
                        let mut v = u32::from(e - b'0');
                        for _ in 0..2 {
                            match bytes.get(i) {
                                Some(&d @ b'0'..=b'7') => {
                                    v = v * 8 + u32::from(d - b'0');
                                    i += 1;
                                }
                                _ => break,
                            }
                        }
                        out.push(v as u8);
                    }
                    // a backslash before a line break joins the lines
                    b'\r' => {
                        if bytes.get(i) == Some(&b'\n') {
                            i += 1;
                        }
                    }
                    b'\n' => {}
                    other => out.push(other),
                }
            }
            b'(' => {
                depth += 1;
                out.push(b);
            }
            b')' if depth == 0 => return (Some(out), i),
            b')' => {
                depth -= 1;
                out.push(b);
            }
            _ => out.push(b),
        }
    }
    (None, i)
}

#[cfg(test)]
fn hex(bytes: &[u8]) -> Option<Vec<u8>> {
    hex_at(bytes).0
}

/// A hex string up to its `>`, and how many bytes were read.
fn hex_at(bytes: &[u8]) -> (Option<Vec<u8>>, usize) {
    let mut digits = Vec::new();
    for (i, &b) in bytes.iter().take(MAX_NAME * 4).enumerate() {
        match b {
            b'>' => {
                if digits.len() % 2 == 1 {
                    digits.push(0);
                }
                let raw = digits.chunks(2).map(|p| p[0] << 4 | p[1]).collect();
                return (Some(raw), i + 1);
            }
            b if b.is_ascii_whitespace() => {}
            b => match (b as char).to_digit(16) {
                Some(d) => digits.push(d as u8),
                None => return (None, i),
            },
        }
    }
    (None, bytes.len().min(MAX_NAME * 4))
}

/// UTF-16BE with a byte order mark, UTF-8 with one, else PDFDocEncoding,
/// read as Latin-1 (the two agree on letters).
fn decode_pdf_text(raw: &[u8]) -> String {
    if let Some(rest) = raw.strip_prefix(&[0xFE, 0xFF]) {
        let units: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| u16::from_be_bytes([p[0], p[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else if let Some(rest) = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        String::from_utf8_lossy(rest).into_owned()
    } else {
        raw.iter().map(|&b| b as char).collect()
    }
}

/// The data of Flate-compressed object streams and metadata streams, where
/// newer PDFs keep the info dictionary and the XMP.
fn flate_streams(bytes: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    let mut from = 0;
    std::iter::from_fn(move || {
        loop {
            let i = find(&bytes[from..], b"stream")?;
            let kw = from + i;
            // A stream's dictionary comes after the keyword before it, so
            // looking back no further than that reads each byte once.
            let floor = from;
            from = kw + 6;
            // "endstream" also ends in "stream"
            if kw >= 3 && &bytes[kw - 3..kw] == b"end" {
                continue;
            }
            let dict = &bytes[kw.saturating_sub(1024).max(floor)..kw];
            let dict = match rfind(dict, b"obj") {
                Some(o) => &dict[o..],
                None => dict,
            };
            let wanted = find(dict, b"/FlateDecode").is_some()
                && (find(dict, b"/ObjStm").is_some() || find(dict, b"/Metadata").is_some());
            let mut data = kw + 6;
            if bytes.get(data) == Some(&b'\r') {
                data += 1;
            }
            if bytes.get(data) == Some(&b'\n') {
                data += 1;
            }
            if !wanted || data >= bytes.len() {
                continue;
            }
            let end = find(&bytes[data..], b"endstream").map_or(bytes.len(), |e| data + e);
            from = end;
            return Some((dict, &bytes[data..end]));
        }
    })
}

fn rfind(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).rposition(|w| w == needle)
}

/// Author fields in XMP: elements and the attribute form CeWL also reads.
fn xmp(text: &str, names: &mut Vec<String>) {
    use std::sync::LazyLock;
    static ELEMENT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?is)<(pdf:Author|xap:Author|xap:creator|dc:creator)\b[^>]*>(.*?)</(?:pdf:Author|xap:Author|xap:creator|dc:creator)>").unwrap()
    });
    static ATTR: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?i)\b(?:pdf:Author|xap:Author|dc:creator)\s*=\s*(?:'([^']*)'|"([^"]*)")"#)
            .unwrap()
    });
    static LI: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?is)<rdf:li\b[^>]*>(.*?)</rdf:li>").unwrap());
    if !text.contains(':') {
        return;
    }
    for m in ELEMENT.captures_iter(text) {
        let inner = &m[2];
        if inner.contains("<rdf:li") {
            for li in LI.captures_iter(inner) {
                names.push(clean(&xml_text(&li[1])));
            }
        } else {
            names.push(clean(&xml_text(inner)));
        }
    }
    for m in ATTR.captures_iter(text) {
        if let Some(v) = m.get(1).or(m.get(2)) {
            names.push(clean(&xml_text(v.as_str())));
        }
    }
}

// ---- Office 2007 and later ----

fn ooxml(bytes: &[u8]) -> Vec<String> {
    use std::sync::LazyLock;
    static FIELD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?s)<(?:\w+:)?(creator|lastModifiedBy)\b[^>]*>(.*?)</(?:\w+:)?(?:creator|lastModifiedBy)>").unwrap()
    });
    let mut names = Vec::new();
    let Ok(mut zip) = zip::ZipArchive::new(Cursor::new(bytes)) else {
        return names;
    };
    let Ok(file) = zip.by_name("docProps/core.xml") else {
        return names;
    };
    let mut xml = Vec::new();
    let _ = file.take(MAX_PART).read_to_end(&mut xml);
    let xml = String::from_utf8_lossy(&xml);
    // creator first, then lastModifiedBy, as CeWL lists them
    for field in ["creator", "lastModifiedBy"] {
        for m in FIELD.captures_iter(&xml) {
            if &m[1] == field {
                names.push(clean(&xml_text(&m[2])));
            }
        }
    }
    names
}

/// Text of an XML element: tags dropped, entities decoded.
fn xml_text(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find(['<', '&']) {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        if rest.starts_with('<') {
            rest = rest.find('>').map_or("", |e| &rest[e + 1..]);
            continue;
        }
        let Some(end) = rest.find(';').filter(|&e| e <= 10) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let entity = &rest[1..end];
        let c = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            e if e.starts_with("#x") || e.starts_with("#X") => u32::from_str_radix(&e[2..], 16)
                .ok()
                .and_then(char::from_u32),
            e if e.starts_with('#') => e[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match c {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

// ---- Office 97-2003 ----

fn ole(bytes: &[u8]) -> Vec<String> {
    let mut names = Vec::new();
    let Ok(mut cfb) = cfb::CompoundFile::open(Cursor::new(bytes)) else {
        return names;
    };
    let Ok(stream) = cfb.open_stream("\u{5}SummaryInformation") else {
        return names;
    };
    let mut data = Vec::new();
    let _ = stream.take(MAX_PART).read_to_end(&mut data);
    // PIDSI_AUTHOR and PIDSI_LASTAUTHOR
    for id in [4, 8] {
        if let Some(s) = summary_property(&data, id) {
            names.push(clean(&s));
        }
    }
    names
}

fn u16_at(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        d.get(at..at.checked_add(2)?)?.try_into().ok()?,
    ))
}

fn u32_at(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        d.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

/// A string property from the first section of a property set stream
/// ([MS-OLEPS]).
fn summary_property(d: &[u8], id: u32) -> Option<String> {
    if u16_at(d, 0)? != 0xFFFE {
        return None;
    }
    let section = u32_at(d, 44)? as usize;
    let count = u32_at(d, section.checked_add(4)?)? as usize;
    let mut codepage = 1252u16;
    let mut value = None;
    for n in 0..count.min(1024) {
        let entry = section.checked_add(8)?.checked_add(n.checked_mul(8)?)?;
        let pid = u32_at(d, entry)?;
        let at = section.checked_add(u32_at(d, entry + 4)? as usize)?;
        if pid == 1 && u32_at(d, at)? & 0xFFFF == 0x0002 {
            codepage = u16_at(d, at + 4)?;
        } else if pid == id {
            value = Some(at);
        }
    }
    let at = value?;
    let kind = u32_at(d, at)? & 0xFFFF;
    let len = u32_at(d, at.checked_add(4)?)? as usize;
    let start = at.checked_add(8)?;
    match kind {
        // VT_LPSTR, in the set's code page
        0x1E => {
            let raw = d.get(start..start.checked_add(len.min(MAX_NAME * 2))?)?;
            Some(decode_codepage(raw, codepage))
        }
        // VT_LPWSTR, a count of UTF-16 code units
        0x1F => {
            let raw = d.get(start..start.checked_add(len.min(MAX_NAME).checked_mul(2)?)?)?;
            let units: Vec<u16> = raw
                .as_chunks::<2>()
                .0
                .iter()
                .map(|p| u16::from_le_bytes([p[0], p[1]]))
                .collect();
            Some(String::from_utf16_lossy(&units))
        }
        _ => None,
    }
}

fn decode_codepage(raw: &[u8], codepage: u16) -> String {
    let raw = raw.split(|&b| b == 0).next().unwrap_or(raw);
    let label: &[u8] = match codepage {
        65001 => return String::from_utf8_lossy(raw).into_owned(),
        874 => b"windows-874",
        932 => b"shift_jis",
        936 => b"gbk",
        949 => b"euc-kr",
        950 => b"big5",
        1250 => b"windows-1250",
        1251 => b"windows-1251",
        1253 => b"windows-1253",
        1254 => b"windows-1254",
        1255 => b"windows-1255",
        1256 => b"windows-1256",
        1257 => b"windows-1257",
        1258 => b"windows-1258",
        10000 => b"macintosh",
        _ => b"windows-1252",
    };
    let enc = encoding_rs::Encoding::for_label(label).unwrap_or(encoding_rs::WINDOWS_1252);
    enc.decode_without_bom_handling(raw).0.into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    #[test]
    fn documents_by_extension_or_type() {
        for path in [
            "/a.pdf",
            "/a.PDF",
            "/a.doc",
            "/a.docx",
            "/a.docm",
            "/a.xls",
            "/a.xlsx",
            "/a.pptx",
            "/a.pps",
            "/a.ppsx",
            "/a.dotx",
            "/a.xlsb",
            "/a.ppam",
            "/a.pdf?x=1",
        ] {
            assert!(
                is_document(&url(&format!("http://h.test{path}")), ""),
                "{path}"
            );
        }
        for path in ["/a.html", "/a", "/pdf", "/a.docz", "/a.zip", "/a.png"] {
            assert!(
                !is_document(&url(&format!("http://h.test{path}")), "text/html"),
                "{path}"
            );
        }
        assert!(is_document(
            &url("http://h.test/get?id=1"),
            "application/pdf"
        ));
        assert!(is_document(
            &url("http://h.test/get"),
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
        ));
    }

    #[test]
    fn pdf_info_strings() {
        let pdf = b"%PDF-1.4\n1 0 obj\n<< /Author (Jane \\(J\\) Doe) /Creator <FEFF004A006F00EB> \
                    /Producer (Ignored) /AuthorTitle (No) >>\nendobj\ntrailer << /Info 1 0 R >>";
        assert_eq!(extract(pdf), ["Jane (J) Doe", "Joë"]);
    }

    #[test]
    fn pdf_literal_escapes() {
        assert_eq!(literal(b"a\\101\\nb(c)d)").unwrap(), b"aA\nb(c)d");
        assert_eq!(literal(b"split\\\r\nline)").unwrap(), b"splitline");
        assert_eq!(literal(b"never closed"), None);
        assert_eq!(hex(b"4A6F 65>").unwrap(), b"Joe");
        assert_eq!(hex(b"4A6>").unwrap(), b"J`");
        assert_eq!(hex(b"zz>"), None);
    }

    #[test]
    fn crafted_pdfs_are_read_in_linear_time() {
        // Each of these used to be read again from every key or keyword,
        // which took many seconds for a few MB.
        let mb = 4 * 1024 * 1024;
        let shapes: [&[u8]; 4] = [
            b"/Author(",
            b"/Author(\\\n\\\n\\\n",
            b"stream",
            b"/Author<0 0 0 ",
        ];
        for shape in shapes {
            let mut pdf = b"%PDF-1.4\n".to_vec();
            while pdf.len() < mb {
                pdf.extend_from_slice(shape);
            }
            let start = std::time::Instant::now();
            extract(&pdf);
            let took = start.elapsed();
            assert!(
                took < std::time::Duration::from_secs(3),
                "{:?}: {took:?}",
                String::from_utf8_lossy(shape)
            );
        }
        // the strings are still found, and one after a cut-off one too
        let mut pdf = b"%PDF-1.4\n/Author (A\\(1\\) B) /Author <4A6F65> /Author (".to_vec();
        pdf.extend_from_slice(&[b'x'; 3000]);
        pdf.extend_from_slice(b") /Author (Last)");
        let names = extract(&pdf);
        assert_eq!(names[..2], ["A(1) B", "Joe"]);
        assert_eq!(names.last().unwrap(), "Last");
    }

    #[test]
    fn pdf_encrypted_info_is_skipped() {
        let pdf = b"%PDF-1.4\n<< /Author (\x8f\x12) >>\ntrailer << /Encrypt 5 0 R >>";
        assert!(extract(pdf).is_empty());
    }

    #[test]
    fn pdf_xmp() {
        let pdf = b"%PDF-1.7\n<x:xmpmeta><rdf:RDF><rdf:Description pdf:Author='Ann Attr'>\
            <dc:creator><rdf:Seq><rdf:li>Bob Li</rdf:li><rdf:li>Cy &amp; Co</rdf:li></rdf:Seq></dc:creator>\
            <xmp:CreatorTool>Writer</xmp:CreatorTool></rdf:Description></rdf:RDF></x:xmpmeta>";
        assert_eq!(extract(pdf), ["Bob Li", "Cy & Co", "Ann Attr"]);
    }

    #[test]
    fn pdf_compressed_object_stream() {
        use flate2::{Compression, write::ZlibEncoder};
        use std::io::Write;
        // object 5 (the info dictionary) and 6 inside one object stream
        let objects = b"5 0 6 33 << /Author (Packed Author) >> << /Creator (Not Info) >>";
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
        enc.write_all(objects).unwrap();
        let data = enc.finish().unwrap();
        let mut pdf = b"%PDF-1.5\n2 0 obj\n<< /Type /ObjStm /N 2 /First 9 /Filter /FlateDecode >>\nstream\r\n".to_vec();
        pdf.extend_from_slice(&data);
        pdf.extend_from_slice(b"\r\nendstream\nendobj\n3 0 obj << /Type /XRef /Info 5 0 R >>");
        assert_eq!(extract(&pdf), ["Packed Author"]);
    }

    #[test]
    fn pdf_info_values_by_reference() {
        let pdf = b"%PDF-1.3\n1 0 obj\n<< /Author 458 0 R /Creator\n460 0 R >>\nendobj\n\
            458 0 obj\n(Dave)\nendobj\n460 0 obj\n<FEFF0057006F00720064>\nendobj\n\
            1458 0 obj (Wrong) endobj\ntrailer << /Size 461 /Info 1 0 R >>";
        assert_eq!(extract(pdf), ["Dave", "Word"]);
    }

    #[test]
    fn pdf_creator_only_from_the_info_dictionary() {
        // an embedded figure's info dictionary, as pdfTeX adds
        let pdf = b"%PDF-1.5\n4 0 obj << /PTEX.InfoDict 9 0 R >> endobj\n\
            9 0 obj << /Creator (Figure Tool) /Author (Figure Author) >> endobj\n\
            1 0 obj << /Creator (TeX) >> endobj\ntrailer << /Info 1 0 R >>";
        // CeWL's scan still finds every literal /Author
        assert_eq!(extract(pdf), ["TeX", "Figure Author"]);
    }

    pub(crate) fn docx(core: &str) -> Vec<u8> {
        use std::io::Write;
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        zip.start_file("[Content_Types].xml", opts).unwrap();
        zip.write_all(b"<Types/>").unwrap();
        zip.start_file("docProps/core.xml", opts).unwrap();
        zip.write_all(core.as_bytes()).unwrap();
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn office_open_xml() {
        let core = r#"<?xml version="1.0"?><cp:coreProperties xmlns:cp="x" xmlns:dc="y">
            <cp:lastModifiedBy>Last &#233;diteur</cp:lastModifiedBy>
            <dc:creator>Dee Creator</dc:creator><dc:title>Not this</dc:title></cp:coreProperties>"#;
        assert_eq!(extract(&docx(core)), ["Dee Creator", "Last éditeur"]);
        // empty fields are dropped
        let core = "<cp:coreProperties><dc:creator></dc:creator></cp:coreProperties>";
        assert!(extract(&docx(core)).is_empty());
    }

    #[test]
    fn xml_entities() {
        assert_eq!(
            xml_text("a&amp;b &lt;c&gt; &#x41;&#66; &bogus; & x"),
            "a&b <c> AB &bogus; & x"
        );
        assert_eq!(xml_text("<b>bold</b> text"), "bold text");
    }

    pub(crate) fn summary_stream(author: &str, last: &str) -> Vec<u8> {
        // header, one section with the code page and two VT_LPSTR properties
        let mut props: Vec<(u32, Vec<u8>)> = vec![(1, {
            let mut v = 2u32.to_le_bytes().to_vec();
            v.extend_from_slice(&1252u16.to_le_bytes());
            v.extend_from_slice(&[0, 0]);
            v
        })];
        for (id, s) in [(4u32, author), (8, last)] {
            let enc = encoding_rs::WINDOWS_1252.encode(s).0;
            let mut v = 0x1Eu32.to_le_bytes().to_vec();
            v.extend_from_slice(&(enc.len() as u32 + 1).to_le_bytes());
            v.extend_from_slice(&enc);
            v.push(0);
            while !v.len().is_multiple_of(4) {
                v.push(0);
            }
            props.push((id, v));
        }
        let mut section = Vec::new();
        let header = 8 + props.len() * 8;
        let mut offset = header;
        let mut table = Vec::new();
        for (id, v) in &props {
            table.extend_from_slice(&id.to_le_bytes());
            table.extend_from_slice(&(offset as u32).to_le_bytes());
            offset += v.len();
        }
        section.extend_from_slice(&(offset as u32).to_le_bytes());
        section.extend_from_slice(&(props.len() as u32).to_le_bytes());
        section.extend_from_slice(&table);
        for (_, v) in &props {
            section.extend_from_slice(v);
        }
        let mut d = vec![0xFE, 0xFF, 0, 0, 0, 0, 0, 0];
        d.extend_from_slice(&[0; 16]);
        d.extend_from_slice(&1u32.to_le_bytes());
        d.extend_from_slice(&[0; 16]);
        d.extend_from_slice(&48u32.to_le_bytes());
        d.extend_from_slice(&section);
        d
    }

    pub(crate) fn doc(author: &str, last: &str) -> Vec<u8> {
        use std::io::Write;
        let mut cfb = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
        cfb.create_stream("\u{5}SummaryInformation")
            .unwrap()
            .write_all(&summary_stream(author, last))
            .unwrap();
        cfb.flush().unwrap();
        cfb.into_inner().into_inner()
    }

    #[test]
    fn office_97_summary_information() {
        assert_eq!(
            extract(&doc("Ole Author", "Señor Last")),
            ["Ole Author", "Señor Last"]
        );
        assert_eq!(
            summary_property(&summary_stream("A", "B"), 4).as_deref(),
            Some("A")
        );
        assert_eq!(summary_property(&summary_stream("A", "B"), 9), None);
        assert_eq!(summary_property(&[0xFE, 0xFF, 0, 0], 4), None);
    }

    #[test]
    fn unknown_or_broken_files_give_nothing() {
        assert!(extract(b"").is_empty());
        assert!(extract(b"<html>").is_empty());
        assert!(extract(b"PK\x03\x04 not really a zip").is_empty());
        assert!(extract(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1, 1, 2]).is_empty());
        let mut cut = docx("<dc:creator>X</dc:creator>");
        cut.truncate(cut.len() / 2);
        assert!(extract(&cut).is_empty());
    }

    #[test]
    fn long_names_are_cut() {
        let long = "x".repeat(5000);
        let pdf = format!("%PDF-1.4 << /Author ({long}) >>");
        let names = extract(pdf.as_bytes());
        assert_eq!(names.len(), 1);
        assert_eq!(names[0].len(), MAX_NAME);
        let pdf = format!("%PDF-1.4 << /Author ({long}");
        assert_eq!(extract(pdf.as_bytes())[0].len(), MAX_NAME);
    }
}
