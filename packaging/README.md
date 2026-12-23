# Packaging and release (M10)

Everything needed to turn the source into a release artifact. `main` is the release line; the compatibility
branches are for the Crafty patch, not for Front Door binaries.

## Release tarball

```bash
bash packaging/release.sh              # build + package
bash packaging/release.sh --no-build   # package an existing target/release/frontdoor
```

Output in `dist/`:

- `frontdoor-v<version>-<arch>.tar.gz` — binary, `profiles.json`, `LICENSE`, `README.md`, `examples/`,
  `BUILD-INFO.txt` (version, commit, arch, UTC time);
- `SHA256SUMS` covering the tarball.

`<version>` comes from `Cargo.toml`; `<arch>` is `uname -m`; the commit is `git rev-parse --short HEAD` (or
`nogit` outside a checkout).

## Container image

The root `Dockerfile` is a multi-stage build: `rust:1-slim-bookworm` compiles with `--locked`, then
`debian:bookworm-slim` carries the binary as the non-root `frontdoor` user (uid 10001).

```bash
docker build -t frontdoor:0.1.0 .
docker run --rm -p 25565:25565 \
  -v "$PWD/frontdoor.toml:/etc/frontdoor/frontdoor.toml:ro" \
  -v "$PWD/tokens:/etc/frontdoor/tokens:ro" \
  -v frontdoor-state:/var/lib/frontdoor \
  frontdoor:0.1.0
```

- Config path: `/etc/frontdoor/frontdoor.toml` (the default `CMD`).
- `profiles.json` is baked at `/opt/frontdoor/profiles.json`; set `profiles_file` accordingly if your config
  does not rely on the working-directory default.
- State must be on a writable volume (`/var/lib/frontdoor`), owned by uid 10001 or readable/writable by it.
- Token files must be `0600` and readable by the container user.

## Cutting a release

`Cargo.toml` is the single source of truth for the version: the tarball name
(`frontdoor-v<version>-<arch>.tar.gz`), `BUILD-INFO.txt` and the Crafty HTTP user agent all come from it.
The workflow refuses a tag that does not match it.

1. Bump `version` in `Cargo.toml` (the lockfile updates on the next build) and commit.
2. Tag and push: `git tag -a vX.Y.Z -m "Front Door vX.Y.Z"` then `git push origin vX.Y.Z`.
3. The tag build runs the tests, builds the tarball + `SHA256SUMS`, pushes the image and publishes the
   release with `release-notes.md` plus GitHub's generated changelog.

## GitHub Actions

`.github/workflows/release.yml` runs on every branch push and on `v*` tags:

- `test` — `cargo test --locked` and `cargo clippy --all-targets --locked -- -D warnings`;
- `package` — runs `packaging/release.sh` and uploads the tarball + `SHA256SUMS` artifact;
- `docker` — builds and pushes the image to GHCR (branch/sha tags, `latest` on the default branch, `v*` on
  release tags);
- `release` — on `v*` tags, creates a GitHub Release with the tarball and `SHA256SUMS`, rendering
  [`release-notes.md`](release-notes.md) and appending GitHub's generated changelog.

Trigger it with a tag push, or manually: `gh workflow run release.yml`.

## Rollback drill

```bash
uv run python packaging/rollback_drill.py \
  --new-bin target/release/frontdoor \
  --old-bin /path/to/previous/frontdoor
```

It starts the new binary (writes registry state), then the old binary on the same state directory, then the
new binary again; each phase must serve the status ping and log no `ERROR`. Prints `ROLLBACK_DRILL_PASS`.

Limits: mock status path only (no Crafty, no Minecraft server); it proves the persisted registry survives a
downgrade/upgrade, not a full player session. If a future release changes the state schema incompatibly, the
drill fails at the rollback phase and the state backup must be restored as well.

## Recorded evidence (2026-12-21, Wyse `ssh wyse-muse`)

- `cargo test`: **73 passed**; `cargo clippy --all-targets` clean; `cargo fmt --check` clean (after the M10
  formatting commit).
- Tarball `frontdoor-v0.1.0-x86_64.tar.gz`, SHA-256
  `83f7da6d0c6e936ef1b4e8c3c7097c4545192fe4a0d6fd5de6e6250af09ae24a` (built from the post-format release
  binary; rebuild after any source change).
- Container smoke: image built, service listening, status ping `26.2 / protocol 776`, players `0/20`, no log
  errors.
- Rollback drill: `ROLLBACK_DRILL_PASS` (new → `fe38a93` old → new, 1 backend preserved).
