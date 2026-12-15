#!/usr/bin/env bash
# Serves the fixture site the screenshots and videos are recorded against.
#
#   demo.sh setup    serve tests/fixtures/site on 127.0.0.1:$CEWL_DEMO_PORT
#   demo.sh clean    stop the server and delete $CEWL_DEMO
#
# Everything lives under $CEWL_DEMO (default $TMPDIR/cewl-demo). The server
# only listens on 127.0.0.1, so nothing is crawled but the fixture site.
set -euo pipefail

demo=${CEWL_DEMO:-${TMPDIR:-/tmp}/cewl-demo}
port=${CEWL_DEMO_PORT:-8000}
bin=${CEWL_BIN:-${CARGO_TARGET_DIR:-target}/release/cewl-rs}
site=$(realpath tests/fixtures/site)

setup() {
	clean
	mkdir -p "$demo/bin" "$demo/work"
	ln -sf "$(realpath "$bin")" "$demo/bin/cewl-rs"
	python3 -m http.server "$port" --bind 127.0.0.1 --directory "$site" >/dev/null 2>&1 &
	echo $! >"$demo/server.pid"
	for _ in $(seq 50); do
		curl -s -o /dev/null "http://127.0.0.1:$port/" && return
		sleep 0.1
	done
	echo "the fixture server didn't start on 127.0.0.1:$port" >&2
	exit 1
}

clean() {
	if [ -f "$demo/server.pid" ]; then
		kill "$(cat "$demo/server.pid")" 2>/dev/null || true
	fi
	rm -rf "$demo"
}

case ${1:-} in
setup) setup ;;
clean) clean ;;
*)
	echo "usage: $0 setup|clean" >&2
	exit 2
	;;
esac
