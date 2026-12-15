# cewl-rs

[![Build](https://github.com/rangertaha/cewl-rs/actions/workflows/release.yml/badge.svg)](https://github.com/rangertaha/cewl-rs/actions/workflows/release.yml) [![Coverage](https://img.shields.io/endpoint?url=https://rangertaha.github.io/cewl-rs/coverage.json)](https://rangertaha.github.io/cewl-rs/) [![Release](https://img.shields.io/github/v/release/rangertaha/cewl-rs)](https://github.com/rangertaha/cewl-rs/releases/latest) [![crates.io](https://img.shields.io/crates/v/cewl-rs.svg)](https://crates.io/crates/cewl-rs) [![Docs](https://img.shields.io/badge/docs-site-blue.svg)](https://rangertaha.github.io/cewl-rs/) [![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE) [![Rust 1.88+](https://img.shields.io/badge/rust-1.88%2B-orange.svg)](https://www.rust-lang.org) [![Dependencies](https://deps.rs/repo/github/rangertaha/cewl-rs/status.svg)](https://deps.rs/repo/github/rangertaha/cewl-rs) [![Downloads](https://img.shields.io/github/downloads/rangertaha/cewl-rs/total)](https://github.com/rangertaha/cewl-rs/releases) [![Stars](https://img.shields.io/github/stars/rangertaha/cewl-rs)](https://github.com/rangertaha/cewl-rs/stargazers)

A Rust rewrite of cewl. Crawls a website and builds a wordlist from its text.

![cewl-rs crawling the fixture site: word counts, the crawl log, emails and filters](docs/images/demo.gif)

Only crawl sites you own or have permission to test.

* Breadth first crawl with depth and page limits, same site (scheme, host and port) by default
* Honors robots.txt unless you pass `--ignore-robots`
* Skips script, style and noscript text; can add alt, title and meta description text
* Unicode word splitting (accents, Greek, Cyrillic and so on)
* Word counts sorted by frequency, plain or JSON output
* Email addresses from page text and mailto links
* Concurrent requests with an optional delay between them
* Custom user agent, headers, proxy and TLS skip

## Requirements

* [Rust](https://www.rust-lang.org/tools/install) 1.88 or newer to build from source

## Installation

Debian/Ubuntu and Fedora/RHEL packages and a tarball are attached to each [release](https://github.com/rangertaha/cewl-rs/releases), for x86_64 and aarch64. All of them hold a static binary, so they install on any distribution release.

```bash
sudo dpkg -i cewl-rs_0.1.0-1_amd64.deb      # or _arm64.deb
sudo rpm -i cewl-rs-0.1.0-1.x86_64.rpm      # or .aarch64.rpm
```

The packages install the man page and bash, zsh and fish completions.

With cargo:

```bash
cargo install cewl-rs
```

From source:

```bash
git clone https://github.com/rangertaha/cewl-rs
cd cewl-rs
make build    # target/release/cewl-rs
make deb rpm  # needs cargo-deb and cargo-generate-rpm
```

## Usage

The examples below crawl the fixture site from `tests/fixtures/site`, served locally:

```bash
python3 -m http.server 8000 --bind 127.0.0.1 --directory tests/fixtures/site
```

As with CeWL, a URL without a scheme gets `http://` (`cewl-rs 127.0.0.1:8000` works too).

Crawl two links deep and show counts. Words are sorted by count, then alphabetically.

```
$ cewl-rs -d 2 -c http://127.0.0.1:8000/
Harbor, 6
coffee, 5
About, 3
Coffee, 3
and, 3
Blog, 2
...
```

![cewl-rs -d 2 -c](docs/images/crawl.png)

Lowercase words of 6 letters or more, one level deep:

```
$ cewl-rs -d 1 -m 6 --lowercase http://127.0.0.1:8000/
coffee
harbor
contact
roasters
brûlée
careers
...
```

Write the wordlist to a file and print the email addresses found:

```
$ cewl-rs -e -w words.txt http://127.0.0.1:8000/
hello@harbor-coffee.test
jobs@harbor-coffee.test
wholesale@harbor-coffee.test
```

Without `-w`, emails are printed after the words under an `Email addresses found:` line. Use `--email-file` to put them in their own file; it implies `-e`, and with `--json` the emails go to that file instead of the JSON.

`-n` leaves out the words and `-g` groups, like CeWL's `-n`, so `cewl-rs -n -e URL` prints only the emails. A `-w` file is still emptied, and `--json` gets empty lists.

`-a` also reads the linked PDF and Office files and lists the names in their metadata, like CeWL's `-a`. These are often the usernames of the people who wrote them:

```
$ cewl-rs -a -d 1 http://127.0.0.1:8765/ | tail -12

Meta data found:
Dave
Jacko
John McNamara
Steve Canny
TeX
Word
XeTeX output 2009.09.21:0949
groff version 1.23.0
jacko
kawait
```

That site links to sample documents from a Kali install. Names that differ only in case are both kept, as CeWL does.

The names are read from the same fields CeWL gets from exiftool:

* PDF: Author and Creator from the document info (also when it's in a compressed object stream), any other `/Author` in the file, and the XMP author and creator fields
* Word, Excel and PowerPoint 2007 and later (docx, xlsx, pptx and the other x and m types): creator and last modified by
* Word, Excel and PowerPoint 97-2003 (doc, xls, ppt): author and last saved by

A link is read as a document when its extension is one of those CeWL reads (pdf, doc, docx, xls, ppt and the like) or its content type says PDF or Office. Up to 20 MB of each is read, in memory, so CeWL's `--meta-temp-dir` and `-k`/`--keep` are accepted and ignored. Documents follow the same robots.txt, offsite, `--exclude` and `--allowed` rules as pages, but their text isn't added to the words. The names come after the emails, under a `Meta data found:` line, or go to `--meta-file` (also `--meta_file`, which implies `-a`). With `--json` they are in a `metadata` list.

`-v` prints what it fetches and skips to stdout, like CeWL, before the words. Use `-w` to keep the wordlist apart (with `--json` the progress goes to stderr):

```
$ cewl-rs -v -d 2 -w words.txt http://127.0.0.1:8000/
fetching http://127.0.0.1:8000/ (depth 0)
skipped http://example.invalid/partner.html: offsite link
fetching http://127.0.0.1:8000/about.html (depth 1)
fetching http://127.0.0.1:8000/blog/index.html (depth 1)
fetching http://127.0.0.1:8000/contact.html (depth 1)
robots.txt disallows http://127.0.0.1:8000/private/secret.html
fetching http://127.0.0.1:8000/blog/first-crop.html (depth 2)
fetching http://127.0.0.1:8000/index.html (depth 2)
skipped http://127.0.0.1:8000/index.html: same content as an earlier page
5 pages, 65 unique words, 3 emails
```

`--json` prints the page count, words with counts and, with `-e`, the emails:

```
$ cewl-rs -d 0 --json -e http://127.0.0.1:8000/
{
  "pages": 1,
  "words": [
    {
      "word": "Coffee",
      "count": 3
    },
    ...
  ],
  "emails": []
}
```

`-g N` also lists groups of N words that appear next to each other on a page, after the words, sorted the same way. Words shorter than `-m` still count towards a group. With `--json` they are in a `groups` list.

```
$ cewl-rs -d 0 -g 2 -c http://127.0.0.1:8000/
...
Coffee Roasters, 2
Harbor Coffee, 2
About Blog, 1
Blog Contact, 1
...
```

Other options:

```
-d, --depth            links to follow from the start page (default 2)
-o, --offsite          follow links to other sites (another host, port or scheme)
-m, --min-length       minimum word length (default 3)
-x, --max-length       maximum word length
    --with-numbers     keep words that contain digits
    --convert-umlauts  turn ä, ö, ü and ß into ae, oe, ue and ss
-n, --no-words         don't print the words or groups
-g, --groups           also list groups of N words next to each other
    --attrs            also read alt/title attributes and meta description/keywords
-a, --meta             list author names from linked PDF and Office files
    --meta-file        write them to this file instead of stdout (implies -a)
-u, --user-agent       default "cewl-rs/0.1.0 (+https://github.com/rangertaha/cewl-rs)"
-H, --header           extra header, e.g. -H "Cookie: a=b", can be repeated
                       (Authorization and Cookie only go to the start host,
                       Proxy-Authorization only to --proxy)
    --auth-type        basic or digest, with --auth-user and --auth-pass
    --proxy            HTTP or HTTPS proxy URL
    --proxy-host       proxy host, with --proxy-port, --proxy-username and
                       --proxy-password (CeWL's --proxy_host and so on)
    --insecure         don't verify TLS certificates
-t, --concurrency      requests at once (default 4)
    --delay            milliseconds between requests
    --timeout          request timeout in seconds (default 10)
    --max-pages        stop after this many pages
    --exclude          file of paths not to follow, one per line
    --allowed          only follow links whose path matches this regex
    --completions      print bash, zsh, fish, elvish or powershell completions
    --man              print the man page
```

Authorization and Cookie headers given with `-H` are only sent to the start host (same host and port), not to another host or port reached by a redirect or with `--offsite`. A Proxy-Authorization header is only sent to the `--proxy` (also when it opens a tunnel for https), never to a site, and is ignored without `--proxy`. Other `-H` headers are sent everywhere.

`--exclude` and `--allowed` work like CeWL's. Each line of the `--exclude` file is a path, with the query if there is one (`/logout`, `/search?q=1`), and links to exactly that path aren't followed. `--allowed` is a regex searched for in a link's path, so `--allowed '^/blog/'` stays under `/blog/`. Both also apply to redirects and, as in CeWL, to the start URL: if it is filtered out nothing is fetched, so `--allowed` has to match the start path too (`--allowed '^/$|^/blog/'`).

`--auth-type basic` or `--auth-type digest` with `--auth-user` and `--auth-pass` logs in with HTTP auth, like CeWL (its `--auth_type`, `--auth_user` and `--auth_pass` spellings work too). Like an Authorization header from `-H`, the credentials only go to the start host. For digest auth the first request gets the server's challenge, and later requests reuse it.

```
$ cewl-rs --auth-type digest --auth-user admin --auth-pass s3cret http://127.0.0.1:8000/
```

CeWL's `--proxy_host`, `--proxy_port` (default 8080), `--proxy_username` and `--proxy_password` also work (or `--proxy-host` and so on). They make the same proxy URL as `--proxy http://user:pass@host:port`.

Without `--proxy`, the `HTTP_PROXY`, `HTTPS_PROXY`, `ALL_PROXY` and `NO_PROXY` environment variables (or their lowercase forms) are used, like curl does. Only http and https proxies are supported.

CeWL's `--keep-js`, `--keep-css` and `--capture-*` options aren't supported; they fail with an error that says so. Run `cewl-rs --help` for the full list. Exit status is 0 on success, 1 on errors (including when no page could be fetched) and 2 on bad arguments. Errors go to stderr; words and `-v` output go to stdout (`-v` to stderr with `--json`).

Ctrl-C (SIGINT) or SIGTERM stops the crawl and writes the words found so far, then exits with 130 or 143. A second signal exits at once.

## Compared with CeWL

`scripts/compare.sh` runs CeWL 6.2.1 and cewl-rs against the same fixture site on 127.0.0.1 and compares the word lists (`make compare`, needs `cewl` installed). Only the output of the two tools is compared.

![cewl -d 2 -c](docs/images/compare-cewl.png) ![cewl-rs -d 2 -c --ignore-robots --attrs](docs/images/compare-cewl-rs.png)

On the fixture site with `-d 2`:

* cewl found 81 unique words. cewl-rs with `--ignore-robots --attrs` found 77, and all 77 are in cewl's list.
* Only in cewl: `old`, `address`, `archive` (from an HTML comment) and `Probat` (cewl keeps the letters of `Probat5`; cewl-rs drops words with digits unless `--with-numbers` is set).
* cewl doesn't fetch robots.txt, so it crawls `/private/`. It also reads alt, title and meta text by default. cewl-rs does neither unless asked, which is why its default list has 65 words.
* With `-a`, both tools found the same 10 names in 14 sample documents from a Kali install (8 PDF, 2 docx, 2 xls, 1 pptx, and a .doc that is really a text file), served on 127.0.0.1. cewl keeps spaces around a name (` XeTeX output ...`); cewl-rs trims them.
* Both split words at anything that isn't a letter or digit, so Chinese or Japanese text between spaces and punctuation is one word. cewl also splits at a combining mark that isn't a letter (the virama in `हिन्दी`, or an accent typed as its own character); cewl-rs keeps it in the word.
* Counts are higher in cewl because it counts `/`, `/index.html` and `/blog/../index.html` as three pages. cewl-rs normalizes URLs and counts pages with the same content once.

The script also builds a 300 page site and crawls it with both tools once. The last run:

```
cewl: 4188 ms
cewl-rs (-t 4): 1462 ms
cewl-rs (-t 1): 1728 ms
word counts on the generated site: identical
```

Single runs vary a lot on a small machine; the medians below are steadier.

### Metrics

`scripts/benchmark.sh` (`make bench`) runs both tools 10 times on each workload, after one warm-up run, against sites served by `python3 -m http.server` on 127.0.0.1. Time is the median wall time. Memory is the peak of each run's own cgroup (`memory.peak`), the largest of the 10 runs. Measured on an x86_64 laptop with a 4-core Intel N95 and 16 GB of RAM, Linux 6.16, against the installed CeWL 6.2.1 on Ruby 3.3.8 and a release build of cewl-rs 0.1.0 (stripped, linked against glibc; the release packages hold a static musl binary).

| | cewl | cewl-rs | cewl-rs / cewl |
|---|---|---|---|
| Output match (`scripts/compare.sh`) | 81 words | 77 words, all in cewl's list | 77 of 81 (95%); word counts on the 300 page site identical |
| Start-up (`-h`) | 609 ms, 30.1 MB | 4.0 ms, 1.9 MB | 0.01x time, 0.06x memory |
| Fixture site, `-d 2 -c` | 595 ms, 30.8 MB | 15.2 ms, 2.8 MB | 0.03x, 0.09x |
| 300 pages, `-d 20 -c` | 1403 ms, 33.9 MB | 236 ms, 4.0 MB | 0.17x, 0.12x |
| 300 pages, `-d 20 -c -g 2 -e` | 1794 ms, 33.7 MB | 272 ms, 4.8 MB | 0.15x, 0.14x |
| 1000 pages, `-d 20 -c` | 8712 ms, 34.3 MB | 1894 ms, 4.6 MB | 0.22x, 0.13x |
| Size on disk | 37 KiB of Ruby, plus ruby and its libraries (8.5 MiB) and gems | 9.1 MiB, plus glibc (3.4 MiB) | |
| Options covered | 31 in 6.2.1, 37 in upstream master | all 31 of 6.2.1, 31 of 37 of master | |

cewl-rs makes 4 requests at once by default and CeWL one. With `-t 1` it took 305 ms on the 300 page site and 4057 ms on the 1000 page one. The 1000 page runs vary a lot for both tools against the one Python test server (fastest runs: cewl 6683 ms, cewl-rs 653 ms). The size row counts files on disk only: CeWL also needs its gems (nokogiri, spider, mini_exiftool and others) and exiftool for `-a`, while cewl-rs is one larger binary that bundles its HTTP, TLS, HTML and document metadata code.

<details>
<summary>Options in CeWL master that cewl-rs doesn't have</summary>

CeWL's master branch (6.3.1, not released yet) adds six options that 6.2.1 doesn't have. cewl-rs fails with an error that names each of them:

* `--keep-js`, `--keep-css`: words from scripts and stylesheets
* `--capture-paths`, `--capture-subdomains`, `--capture-domain`, `--capture-url-structure`: words from URLs

`--keep` and `--meta-temp-dir` are accepted and do nothing, since cewl-rs reads documents in memory. `--debug` is the same as `-v`.
</details>

CeWL's repository has no test suite, so there are no upstream test cases to rerun; `tests/e2e` holds this project's own cases, run against both tools by `make compare`.

Original project (per github.com/digininja/CeWL, 2026-12-15): latest release 6.2.1 (2024-07-30), last commit 2026-12-01, licensed CC BY-SA 2.0 UK or GPL-3.0+, 4 open issues, not archived. Compared build: Kali's cewl 6.2.1-1, the Debian package with 2 patches over upstream 6.2.1 (per salsa.debian.org/pkg-security-team/cewl); both only fix names and library paths in fab-cewl, so they don't change anything compared here.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Changes are listed in [CHANGELOG.md](CHANGELOG.md).

## License

MIT, see [LICENSE](LICENSE). cewl-rs is a separate implementation and shares no code with CeWL.
