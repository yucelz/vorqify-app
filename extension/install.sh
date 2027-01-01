#!/bin/bash
# Builds the extension and installs it in VS Code on this computer.
# With --beta it only makes the file vorqify-beta.vsix, for people who try the beta. It has no sharing program,
# so the same file works on every system.
set -euo pipefail
cd "$(dirname "$0")"
BETA=; [ "${1:-}" = --beta ] && BETA=yes

if [ -z "$BETA" ] && ! command -v code > /dev/null; then
  echo "The command 'code' is missing. Install VS Code first: https://code.visualstudio.com"
  echo "On a Mac, open VS Code, press Cmd+Shift+P and choose: Shell Command: Install 'code' command in PATH"
  exit 1
fi

# The sharing program comes with the extension. So far it works only on Linux.
rm -rf bin
if [ -z "$BETA" ] && [ "$(uname -s)" = Linux ]; then
  if ! command -v cargo > /dev/null; then
    echo "First run this, then start again:"
    echo "    curl -fsS https://sh.rustup.rs | sh -s -- -y && source ~/.cargo/env"
    exit 1
  fi
  echo "Building the sharing program, a few minutes the first time"
  (cd .. && cargo build --release --locked -p vorqify-agent)
  mkdir bin
  cp ../target/release/vorqify-agent bin/
fi

# VS Code keeps showing the old pictures if the version stays the same.
VERSION=0.1.$(git rev-list --count HEAD)
BUILD="npm ci --no-audit --no-fund && npm run package -- $VERSION --no-update-package-json"
NODE=$(node --version 2>/dev/null | sed 's/^v//; s/\..*//' || true)
if [ "${NODE:-0}" -ge 22 ]; then
  sh -c "$BUILD"
else
  echo "Building in Docker, because Node.js 22 or newer is not installed"
  DOCKER=docker
  docker info > /dev/null 2>&1 || DOCKER="sudo docker"
  $DOCKER run --rm -v "$PWD:/src" -w /src -u "$(id -u):$(id -g)" -e HOME=/tmp node:22-slim sh -c "$BUILD"
fi
if [ -n "$BETA" ]; then
  mv vorqify.vsix vorqify-beta.vsix
  echo "Done: extension/vorqify-beta.vsix, version $VERSION"
  exit
fi
code --install-extension vorqify.vsix --force
echo "Done. If VS Code is open, press Ctrl+Shift+P there and choose: Developer: Reload Window"
