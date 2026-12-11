#!/usr/bin/env python3
"""Diffs MacDown's real HTML against ours, ignoring blank lines.

  tools/compare_html.py reference.html ours.html

Reference HTML comes from the installed app:  tell application "MacDown"
to get html of front document  (see docs/parity.md).
"""
import difflib, sys

def norm(path):
    return [l.rstrip() for l in open(path, encoding="utf-8").read().splitlines() if l.strip()]

a, b = norm(sys.argv[1]), norm(sys.argv[2])
diff = list(difflib.unified_diff(a, b, "macdown", "macdown-rs", lineterm="", n=1))
print("\n".join(diff) if diff else "identical (ignoring blank lines)")
sys.exit(1 if diff else 0)
