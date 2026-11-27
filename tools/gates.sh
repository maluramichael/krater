#!/usr/bin/env bash
# Alle Gates von krater. Muss vor jedem Commit grün sein (Mac und beast, Git Bash).
set -euo pipefail
cd "$(dirname "$0")/.."

step() { printf '\n== %s\n' "$*"; }

step "cargo fmt --check"
cargo fmt --all --check
step "cargo clippy"
cargo clippy --workspace --all-targets -- -D warnings
step "cargo test"
cargo test --workspace
step "cargo build --release"
cargo build --workspace --release
step "cargo deny check"
cargo deny check

printf '\nGates grün.\n'
