#!/bin/bash
# Runs on the MacBook. home_test.py fills in ADDRESS and sends this file.
set -euo pipefail
ADDRESS=@ADDRESS@
FOLDER=$HOME/vorqify-home-test

if ! command -v docker > /dev/null || ! docker info > /dev/null 2>&1; then
  echo "Docker is not running. Install Docker Desktop for Mac with Intel chip, open it once,"
  echo "wait until it says it is running, and then run the same command again:"
  echo "    https://docs.docker.com/desktop/setup/install/mac-install/"
  exit 1
fi

echo "Getting the test from the Ubuntu computer"
rm -rf "$FOLDER"
mkdir -p "$FOLDER"
curl -f --progress-bar "$ADDRESS/files.tar" | tar -xf - -C "$FOLDER"

echo "Starting. Keep this window open. To stop, press Ctrl+C"
docker rm -f vorqify-home-test > /dev/null 2>&1 || true
exec docker run --rm --init --name vorqify-home-test --platform linux/amd64 \
  -v "$FOLDER:/test" ubuntu:24.04 bash /test/container.sh
