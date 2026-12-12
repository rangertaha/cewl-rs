#!/usr/bin/env bash
# Runs cewl and cewl-rs against the same local fixture site and compares the
# word lists. Only uses a server on 127.0.0.1.
#
# Usage: scripts/compare.sh [path/to/cewl-rs] [pages]
#   pages: size of the generated site used for timing (default 300)
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BIN="${1:-$ROOT/target/release/cewl-rs}"
PAGES="${2:-300}"
SITE="$ROOT/tests/fixtures/site"

# curl, cewl and cewl-rs all honour proxy variables; keep every request local.
unset HTTP_PROXY http_proxy HTTPS_PROXY https_proxy ALL_PROXY all_proxy NO_PROXY no_proxy

command -v cewl >/dev/null || { echo "cewl is not installed"; exit 1; }
[ -x "$BIN" ] || { echo "build cewl-rs first: cargo build --release"; exit 1; }

WORK="$(mktemp -d)"
SERVER_PID=""
cleanup() {
    [ -n "$SERVER_PID" ] && kill "$SERVER_PID" 2>/dev/null || true
    rm -rf "$WORK"
}
trap cleanup EXIT

free_port() {
    python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])'
}

serve() {
    [ -n "$SERVER_PID" ] && kill "$SERVER_PID" 2>/dev/null || true
    PORT="$(free_port)"
    python3 -m http.server "$PORT" --bind 127.0.0.1 --directory "$1" >/dev/null 2>&1 &
    SERVER_PID=$!
    for _ in $(seq 50); do
        curl -s -o /dev/null "http://127.0.0.1:$PORT/" && return
        sleep 0.1
    done
    echo "server did not start"; exit 1
}

now_ms() { date +%s%3N; }

# cewl prints a banner line; strip it and the count suffix.
words_only() { grep -v '^CeWL ' "$1" | sed 's/, [0-9]*$//' | grep -v '^$' | sort -u; }

serve "$SITE"
URL="http://127.0.0.1:$PORT/"
echo "fixture site: $URL"

(cd "$WORK" && cewl -d 2 -m 3 -c "$URL" > "$WORK/cewl.txt")
"$BIN" -d 2 -m 3 -c "$URL" > "$WORK/rs-default.txt"
# closest match to cewl's defaults: no robots.txt, read alt/title/meta too
"$BIN" -d 2 -m 3 -c --ignore-robots --attrs "$URL" > "$WORK/rs.txt"

words_only "$WORK/cewl.txt" > "$WORK/cewl.words"
words_only "$WORK/rs.txt" > "$WORK/rs.words"
words_only "$WORK/rs-default.txt" > "$WORK/rs-default.words"

both=$(comm -12 "$WORK/cewl.words" "$WORK/rs.words" | wc -l)
echo
echo "unique words: cewl $(wc -l < "$WORK/cewl.words"), cewl-rs --ignore-robots --attrs $(wc -l < "$WORK/rs.words"), cewl-rs defaults $(wc -l < "$WORK/rs-default.words")"
echo "in both: $both"
echo "only in cewl: $(comm -23 "$WORK/cewl.words" "$WORK/rs.words" | tr '\n' ' ')"
echo "only in cewl-rs: $(comm -13 "$WORK/cewl.words" "$WORK/rs.words" | tr '\n' ' ')"
echo "only in cewl (vs cewl-rs defaults): $(comm -23 "$WORK/cewl.words" "$WORK/rs-default.words" | tr '\n' ' ')"
echo
echo "top 10 counts (cewl | cewl-rs --ignore-robots --attrs):"
paste -d '|' <(grep -v '^CeWL ' "$WORK/cewl.txt" | head -10) <(head -10 "$WORK/rs.txt") | column -t -s '|'

# Timing on a generated site
GEN="$WORK/gen"
python3 - "$GEN" "$PAGES" <<'PY'
import os, random, sys
root, pages = sys.argv[1], int(sys.argv[2])
random.seed(1)
vocab = [f"{a}{b}" for a in ("lorem", "ipsum", "dolor", "amet", "harbor", "roast", "crema", "bean")
         for b in ("", "s", "ed", "ing", "er", "ly", "ness", "ful")]
os.makedirs(root, exist_ok=True)
for i in range(pages):
    kids = [c for c in (2 * i + 1, 2 * i + 2) if c < pages]
    links = "".join(f'<a href="p{c}.html">page {c}</a> ' for c in kids)
    text = " ".join(random.choice(vocab) for _ in range(400))
    name = "index.html" if i == 0 else f"p{i}.html"
    with open(os.path.join(root, name), "w") as f:
        f.write(f"<html><head><title>Page {i}</title></head><body><p>{text}</p>{links}</body></html>")
PY
serve "$GEN"
URL="http://127.0.0.1:$PORT/"
DEPTH=20
echo
echo "timing on a generated site with $PAGES pages (depth $DEPTH):"
t=$(now_ms); (cd "$WORK" && cewl -d "$DEPTH" -c "$URL" > "$WORK/cewl-gen.txt"); cewl_ms=$(( $(now_ms) - t ))
t=$(now_ms); "$BIN" -d "$DEPTH" -c "$URL" > "$WORK/rs-gen.txt"; rs_ms=$(( $(now_ms) - t ))
t=$(now_ms); "$BIN" -d "$DEPTH" -c -t 1 "$URL" > "$WORK/rs-gen1.txt"; rs1_ms=$(( $(now_ms) - t ))
echo "cewl: ${cewl_ms} ms"
echo "cewl-rs (-t 4): ${rs_ms} ms"
echo "cewl-rs (-t 1): ${rs1_ms} ms"
if diff -q <(grep -v '^CeWL ' "$WORK/cewl-gen.txt" | sort) <(sort "$WORK/rs-gen.txt") >/dev/null; then
    echo "word counts on the generated site: identical"
else
    echo "word counts on the generated site: differ"
fi
