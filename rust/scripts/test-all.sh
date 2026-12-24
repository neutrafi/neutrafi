#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$repo_root"

# First, because the desktop crate embeds this bundle and does not build without it.
printf '\n== Production frontend bundle ==\n'
cd ui
if [ ! -d node_modules ]; then
  npm ci
fi
npm run build
cd "$repo_root"

printf '\n== Rust format ==\n'
cargo fmt --all -- --check

printf '\n== Clippy ==\n'
cargo clippy --workspace --all-targets -- -D warnings

printf '\n== Rust tests ==\n'
cargo test --workspace

cd ui

printf '\n== TypeScript ==\n'
npm run typecheck

printf '\n== ESLint ==\n'
npm run lint

printf '\n== Prettier ==\n'
npm run format:check

printf '\n== Component tests ==\n'
npm test

printf '\n== Browser E2E ==\n'
npm run test:e2e

printf '\n== Tauri desktop build ==\n'
cd "$repo_root"
cargo build -p neutrafi-desktop

printf '\nAll Rust, TypeScript, component, Playwright and Tauri checks passed.\n'
