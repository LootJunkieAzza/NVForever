#!/usr/bin/env bash
# The CI test builds' own crates at opt-level 1 (#8816). The build is most of each test
# step, and most of the build is LLVM optimising the workspace's crates. Every other
# package keeps release's settings exactly (opt-level 3, 16 codegen units), so their
# artifacts match what the job's cache holds.
#
# Appended to the checkout's .cargo/config.toml, which both workspaces read (engine/ has
# none of its own), so the commands stay the `cargo test --release` that CLAUDE.md lists,
# Cargo.toml and local and shipped builds are unchanged, and a build outside the checkout
# (the Rust SDK template in $RUNNER_TEMP) keeps real release settings. The jobs that run
# this have a rust-cache key of their own: the override changes every package's
# fingerprint, not rust-cache's key.
set -euo pipefail
cfg="${GITHUB_WORKSPACE:-.}/.cargo/config.toml"
if grep -q '^\[profile\.' "$cfg" 2>/dev/null; then
  echo "$cfg already sets a profile; not appending a second one" >&2
  exit 1
fi
# A leading blank line: the file may not end in a newline.
cat >> "$cfg" <<'TOML'

[profile.release]
opt-level = 1
codegen-units = 256
[profile.release.package."*"]
opt-level = 3
codegen-units = 16
TOML
echo "CI test profile appended to $cfg"
