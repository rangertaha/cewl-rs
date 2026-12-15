# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Word groups with `-g`/`--groups N`, like CeWL: groups of N words next to each other, listed after the words and in `--json`
- `--exclude FILE` and `--allowed REGEX` to skip paths or only follow matching ones, like CeWL; they also apply to redirects and to the start URL
- Basic and digest auth with `--auth-type`, `--auth-user` and `--auth-pass` (also CeWL's `--auth_type` spellings), only sent to the start host
- `-a`/`--meta` lists the author names in the metadata of linked PDF and Office files (docx, xlsx, pptx and the 97-2003 doc, xls, ppt), like CeWL's `-a`, without exiftool. `--meta-file` (also `--meta_file`) writes them to a file, and `--json` has them in `metadata`
- A start URL without a scheme gets `http://`, like CeWL
- `--convert-umlauts` turns ä, ö, ü and ß (and the capitals) into ae, oe, ue and ss, like CeWL, in words and word groups
- `-n`/`--no-words` leaves out the words and groups, like CeWL, e.g. to only collect emails or metadata
- CeWL's `--proxy_host`, `--proxy_port`, `--proxy_username` and `--proxy_password` (also with dashes), as another way to give `--proxy`
- CeWL's `--keep-js`, `--keep-css` and `--capture-*` options, which cewl-rs doesn't support, give an error that names them

### Changed

- `-o` is `--offsite` and `-w`/`--write` writes the wordlist, as in CeWL (`--output` still works). CeWL's `--ua`, `--min_word_length`, `--max_word_length`, `--email_file` and `--debug` spellings are accepted too
- `-v` progress goes to stdout before the words, like CeWL's (to stderr with `--json`), and names the offsite links it skips
- `-k` is CeWL's `--keep`, accepted and ignored, so it no longer turns off TLS checks; use `--insecure` for that

### Fixed

- With `-e -a -w FILE` the metadata names on stdout get their `Meta data found:` line again, so they don't run into the emails
- A bad `--proxy-host`, or an Authorization header with `--auth-type`, exits with 2 like other usage errors instead of 1
- `--exclude` and `--allowed` also apply when the start URL redirects
- A page is only fetched once the pages less deep are done, so a slow page can no longer make a link look deeper than it is or have its links skipped as a copy of a deeper page
- `-a` reads each byte of a PDF once when looking for author strings and streams, so a crafted PDF no longer takes tens of seconds
- With `-v`, the emails and metadata names on stdout get their header line, so they don't run into the progress lines
- A page that doesn't give its charset and isn't UTF-8 is read as windows-1252, as browsers do, so its accented words are kept
- Words are runs of letters and digits, as in CeWL, so Chinese and Japanese text between spaces and punctuation is kept as one word instead of being split into single characters
- A password in the start URL (`http://user:pass@host/`) is shown as `***` in `-v` lines and errors instead of in full
- A link or redirect to another port or scheme on the same host is offsite, as in CeWL, so it's only followed with `-o`
- Words are split at apostrophes, as in CeWL, so `don't` gives `don` and `t`
- The words and links of an HTML error page (a custom 404, say) are used, as in CeWL, which reads every response but a redirect or a 401
- A page that would keep the HTML parser busy for minutes (elements nested thousands deep, or a tag with a huge number of attributes) is read up to the point where it has done about a second of work
- `--lowercase` lowercases letter by letter, like CeWL, so a final capital sigma becomes σ, not ς

## [0.1.0] - 2026-12-12

### Added

- Breadth first crawler with depth, page count and same host limits (`-d`, `--max-pages`, `--offsite`)
- Honors robots.txt by default, `--ignore-robots` to skip it
- Redirects get the same robots.txt and same host checks as links
- Unicode word splitting with min/max length, lowercase and number options
- Pages are decoded using the charset from the Content-Type header or a `<meta>` tag
- Reads at most 10 MiB of a page and 512 KiB of robots.txt
- Words sorted by frequency, with counts (`-c`) or as JSON (`--json`)
- Email extraction from page text and mailto links (`-e`, `--email-file`)
- Optional alt, title and meta description/keywords text (`--attrs`)
- User agent, extra headers, proxy (or the proxy environment variables), TLS skip, concurrency, delay and timeout options
- Authorization and Cookie from `-H` are only sent to the start host, Proxy-Authorization only to `--proxy`
- Pages with the same content under different URLs are counted once
- Ctrl-C or SIGTERM stops the crawl and still writes the words found so far
- Man page and shell completions (`--man`, `--completions`)
- Debian and RPM packages and a tarball for x86_64 and aarch64, all with a static musl binary

[Unreleased]: https://github.com/rangertaha/cewl-rs/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/rangertaha/cewl-rs/releases/tag/v0.1.0
