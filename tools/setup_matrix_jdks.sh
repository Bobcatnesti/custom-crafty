#!/usr/bin/env bash
# User-local portable JDKs for the M8 version matrix (Wyse, no sudo).
# Downloads Adoptium tarballs into ~/dev/mc-matrix/jdks/jdk<N> (skips ones
# already present). Removal: rm -rf ~/dev/mc-matrix/jdks (recorded in
# docs/ENVIRONMENT.md). Era map: MC>=1.20.5 -> 21 (26.x -> 25), 1.18-1.20.4 -> 17,
# <=1.17 -> 8/17 (1.17 prefers 16; 17 is tried first), <=1.12 -> 8.
set -uo pipefail
BASE="$HOME/dev/mc-matrix/jdks"
mkdir -p "$BASE"
for V in 8 17 21 25; do
  DEST="$BASE/jdk$V"
  if [ -x "$DEST/bin/java" ]; then
    echo "jdk$V present"
    continue
  fi
  echo "=== downloading JDK $V ==="
  TMP="$BASE/jdk$V.tar.gz"
  curl -sL -m 900 -o "$TMP" "https://api.adoptium.net/v3/binary/latest/$V/ga/linux/x64/jdk/hotspot/normal/eclipse" || exit 1
  mkdir -p "$DEST"
  tar -xzf "$TMP" -C "$DEST" --strip-components=1 || exit 1
  rm -f "$TMP"
done
for V in 8 17 21 25; do
  echo "--- jdk$V ---"
  "$BASE/jdk$V/bin/java" -version 2>&1 | head -1
done
echo JDK_SETUP_DONE
