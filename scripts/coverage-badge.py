#!/usr/bin/env python3
"""Turns `cargo llvm-cov --json --summary-only` output into a shields.io endpoint file.

Usage: scripts/coverage-badge.py llvm-cov.json coverage.json
"""
import json
import sys

src, dest = sys.argv[1], sys.argv[2]
pct = json.load(open(src))["data"][0]["totals"]["lines"]["percent"]
colors = [(90, "brightgreen"), (80, "green"), (70, "yellowgreen"), (60, "yellow"), (0, "red")]
color = next(c for limit, c in colors if pct >= limit)
badge = {"schemaVersion": 1, "label": "coverage", "message": f"{pct:.0f}%", "color": color}
with open(dest, "w") as f:
    json.dump(badge, f)
print(badge)
