# Screenshots and recordings

The screenshots in the README and the video on the docs site are made from
real sessions by `record.py`. A tape in `tapes/` is a script: it serves the
fixture site with `demo.sh`, runs commands in a pseudo-terminal, types and
presses keys, and saves PNG screenshots, an MP4 and a GIF. The terminal is
emulated with [pyte](https://github.com/selectel/pyte) and drawn with
[Pillow](https://python-pillow.org/), so it needs no display, only `ffmpeg`
and a monospace font (Fira Code or DejaVu Sans Mono).

```sh
pip install -r docs/media/requirements.txt
make media                                        # build cewl-rs and record every tape
python3 docs/media/record.py docs/media/tapes/demo.tape
```

`demo.sh setup` serves `tests/fixtures/site` on 127.0.0.1:8000 (set
`CEWL_DEMO_PORT` for another port) and links the binary into `$CEWL_DEMO/bin`
(default `$TMPDIR/cewl-demo`). `demo.sh clean` stops the server and deletes
that directory. Nothing but the local fixture site is crawled. The
`compare-*` tapes need CeWL installed.

| Command | Does |
|---------|------|
| `set cols 100`, `set rows 34`, `set title "..."` | terminal size and window title |
| `env NAME=value` | environment for everything after it |
| `sh command` | runs a setup command outside the recording |
| `cleanup command` | runs at the end, even if the tape fails |
| `cd dir` | working directory for `spawn` |
| `spawn command` | starts the recorded terminal |
| `type "text"`, `enter`, `key name [count]` | types and presses keys (`ctrl+c`, `esc`, `up`, ...) |
| `sleep seconds`, `wait regex [timeout]` | waits a while, or until the screen shows something |
| `hide`, `show` | pauses and resumes the recording |
| `snapshot path.png [trim]` | saves the screen; `trim` ends it after the last line of text |
| `output path.mp4`, `gif path.gif start end` | the video, and a GIF clip of it |
