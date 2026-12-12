#!/bin/bash
# usage: sets.sh <tag> <shots...>  -> target/ui-harness/shots/<tag>-<set>-<shot>.png
# The matrix of the redesign (docs/ui.md): light, dark and glass(45) at 1180x800 with device scale 1, 1.5 and 2, light and glass at the 900x620
# minimum, forced colors, light at 720x496 (the minimum at 125 % text). Env MATRIX=small runs light/dark/glass at 1180x800 scale 1 only.
cd "$(dirname "$0")"; tag=$1; shift
shoot() { local name=$1 w=$2 h=$3; shift 3; env "$@" python shoot.py shots/$tag-$name $w $h $SHOTS >/dev/null; }
SHOTS="$*"
shoot light 1180 800 THEME=light
shoot dark 1180 800 THEME=dark
shoot glass 1180 800 THEME=glass ALPHA=45
if [ "$MATRIX" != small ]; then
  shoot light-s15 1180 800 THEME=light DSF=1.5
  shoot dark-s15 1180 800 THEME=dark DSF=1.5
  shoot glass-s15 1180 800 THEME=glass ALPHA=45 DSF=1.5
  shoot light-s2 1180 800 THEME=light DSF=2
  shoot dark-s2 1180 800 THEME=dark DSF=2
  shoot glass-s2 1180 800 THEME=glass ALPHA=45 DSF=2
  shoot light-min 900 620 THEME=light
  shoot glass-min 900 620 THEME=glass ALPHA=45
  shoot hc 1180 800 THEME=dark EDGE_FLAGS=--force-high-contrast
  shoot light-xs 720 496 THEME=light
fi
echo "done: $(cd ../../target/ui-harness/shots && pwd)"
