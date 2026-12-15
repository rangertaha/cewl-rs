#!/usr/bin/env bash
# Times cewl and cewl-rs on the same sites and measures their peak memory
# and size. Like compare.sh, it only crawls servers on 127.0.0.1: the
# fixture site and generated sites of 300 and 1000 pages.
#
# Usage: scripts/benchmark.sh [path/to/cewl-rs] [runs]
#   Builds the release binary first when no path is given. Peak memory is
#   cgroup memory.peak per run (scripts/bench.py); it shows n/a without
#   systemd user delegation.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
RUNS="${2:-10}"
SITE="$ROOT/tests/fixtures/site"

unset HTTP_PROXY http_proxy HTTPS_PROXY https_proxy ALL_PROXY all_proxy NO_PROXY no_proxy

command -v cewl >/dev/null || { echo "cewl is not installed"; exit 1; }
if [ -n "${1:-}" ]; then
    BIN="$1"
else
    (cd "$ROOT" && cargo build --release --locked --quiet)
    BIN="${CARGO_TARGET_DIR:-$ROOT/target}/release/cewl-rs"
fi
BIN="$(realpath "$BIN")"

WORK="$(mktemp -d)"
PIDS=()
cleanup() {
    for p in "${PIDS[@]}"; do kill "$p" 2>/dev/null || true; done
    rm -rf "$WORK"
}
trap cleanup EXIT

free_port() {
    python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])'
}

# serve DIR: starts a server on 127.0.0.1 and sets URL.
serve() {
    local port
    port="$(free_port)"
    python3 -m http.server "$port" --bind 127.0.0.1 --directory "$1" >/dev/null 2>&1 &
    PIDS+=($!)
    URL="http://127.0.0.1:$port/"
    for _ in $(seq 50); do
        curl -s -o /dev/null "$URL" && return
        sleep 0.1
    done
    echo "server did not start"; exit 1
}

# The same generated site as compare.sh: a binary tree of pages with 400
# random words each.
gen_site() {
    python3 - "$1" "$2" <<'PY'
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
}

bench() {
    echo
    echo "== $1"
    shift
    (cd "$WORK" && python3 "$ROOT/scripts/bench.py" -n "$RUNS" -- "$@")
}

serve "$SITE"
FIXTURE="$URL"
gen_site "$WORK/gen300" 300
serve "$WORK/gen300"
GEN300="$URL"
gen_site "$WORK/gen1000" 1000
serve "$WORK/gen1000"
GEN1000="$URL"

echo "cewl: $(cewl -h 2>&1 | grep -m1 '^CeWL')"
echo "cewl-rs: $("$BIN" --version)"
echo "runs per measurement: $RUNS (after one warm-up run)"

bench "start-up (-h)" \
    cewl "cewl -h" -- \
    cewl-rs "$BIN -h"
bench "fixture site, -d 2 -c" \
    cewl "cewl -d 2 -c $FIXTURE" -- \
    cewl-rs "$BIN -d 2 -c $FIXTURE"
bench "300 pages, -d 20 -c" \
    cewl "cewl -d 20 -c $GEN300" -- \
    cewl-rs "$BIN -d 20 -c $GEN300" -- \
    "cewl-rs -t 1" "$BIN -d 20 -c -t 1 $GEN300"
bench "300 pages, -d 20 -c -g 2 -e" \
    cewl "cewl -d 20 -c -g 2 -e $GEN300" -- \
    cewl-rs "$BIN -d 20 -c -g 2 -e $GEN300"
bench "1000 pages, -d 20 -c" \
    cewl "cewl -d 20 -c $GEN1000" -- \
    cewl-rs "$BIN -d 20 -c $GEN1000" -- \
    "cewl-rs -t 1" "$BIN -d 20 -c -t 1 $GEN1000"

# Sizes on disk. cewl is a Ruby script, so count the interpreter and the
# libraries it links, not its gems.
kib() { stat -Lc %s "$@" | awk '{ s += $1 } END { printf "%d", (s + 1023) / 1024 }'; }
libs() { ldd "$1" | awk '/=> \//{print $3} /^\t\/lib/{print $1}'; }
CEWL="$(command -v cewl)"
RUBY="$(readlink -f "$(command -v ruby)")"
echo
echo "== size on disk"
echo "cewl: $(kib "$CEWL" /usr/lib/ruby/vendor_ruby/cewl_lib.rb) KiB of Ruby," \
    "on ruby $(kib "$RUBY") KiB + linked libraries $(kib $(libs "$RUBY")) KiB"
echo "cewl-rs: $(kib "$BIN") KiB ($(file -b "$BIN" | cut -d, -f1-2))," \
    "+ linked libraries $(kib $(libs "$BIN")) KiB"
