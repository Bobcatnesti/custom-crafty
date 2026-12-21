#!/usr/bin/env bash
# Build the Front Door release tarball (M10).
# Run from anywhere; it works in the repo root. Output: dist/.
#   packaging/release.sh            # build + package
#   packaging/release.sh --no-build # package the existing target/release binary
set -euo pipefail

cd "$(dirname "$0")/.."

VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
ARCH=$(uname -m)
SHA=$(git rev-parse --short HEAD 2>/dev/null || echo nogit)
NAME="frontdoor-v${VERSION}-${ARCH}"
STAGE="dist/${NAME}"

if [[ "${1:-}" != "--no-build" ]]; then
  cargo build --release --locked
fi
test -x target/release/frontdoor || { echo "missing target/release/frontdoor" >&2; exit 1; }

rm -rf "$STAGE" "dist/${NAME}.tar.gz"
mkdir -p "$STAGE"
cp target/release/frontdoor profiles.json LICENSE README.md "$STAGE/"
cp -r examples "$STAGE/"
cat > "$STAGE/BUILD-INFO.txt" <<EOF
name:    ${NAME}
version: ${VERSION}
commit:  ${SHA}
arch:    ${ARCH}
built:   $(date -u +%Y-%m-%dT%H:%M:%SZ)
EOF

tar -C dist -czf "dist/${NAME}.tar.gz" "$NAME"
(cd dist && sha256sum "${NAME}.tar.gz" > SHA256SUMS)
echo "built dist/${NAME}.tar.gz"
cat dist/SHA256SUMS
