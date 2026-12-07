#!/bin/bash
# usage: sets.sh <tag> <shots...>  -> target/ui-harness/shots/<tag>-{dark,light,hc,narrow,wide}-<shot>.png
cd "$(dirname "$0")"; tag=$1; shift
THEME=dark python shoot.py shots/$tag-dark 1280 860 "$@" >/dev/null
THEME=light python shoot.py shots/$tag-light 1280 860 "$@" >/dev/null
THEME=dark EDGE_FLAGS=--force-high-contrast python shoot.py shots/$tag-hc 1280 860 "$@" >/dev/null
THEME=dark python shoot.py shots/$tag-narrow 900 620 "$@" >/dev/null
THEME=light python shoot.py shots/$tag-wide 1920 1080 "$@" >/dev/null
echo "done: $(cd ../../target/ui-harness/shots && pwd)"
