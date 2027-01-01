#!/bin/bash
# A new computer joins a running group with one command, on your own NVIDIA card.
# Free. Everything runs on this computer, see README.md.
set -euo pipefail
cd "$(dirname "$0")/../.."

VERSION=v0.80.18
RELEASE=https://github.com/Mesh-LLM/skippy/releases/download/$VERSION
MODEL_SHA=b139949c5bd74937ad8ed8c8cf3d9ffb1e99c866c823204dc42c0d91fa181897   # Qwen3 1.7B, 1.1 GB
RUN=$PWD/prototype/run
export SKIPPY_ANALYTICS=0

say() { echo; echo "[$(date +%H:%M:%S)] $*"; }
trap 'echo "The script stopped at line $LINENO: $BASH_COMMAND"' ERR

for need in "nvidia-smi:the driver of your NVIDIA card" "cc:sudo apt install -y build-essential" \
            "curl:sudo apt install -y curl" \
            "cargo:curl -fsS https://sh.rustup.rs | sh -s -- -y && source ~/.cargo/env"; do
  if ! command -v "${need%%:*}" > /dev/null; then
    echo "This is missing: ${need#*:}"
    exit 1
  fi
done
nvidia-smi --query-gpu=name,memory.free --format=csv,noheader
VORQIFY_AGENT=$PWD/target/release/vorqify-agent python3 prototype/join_test.py ports || exit 1

mkdir -p "$RUN/downloads" "$RUN/engine-cpu"
for KIND in cpu cuda12; do
  ARCHIVE=skippy-$VERSION-linux-x86_64-$KIND.tar.gz
  curl -fsSL -o "$RUN/downloads/$ARCHIVE.sha256" "$RELEASE/$ARCHIVE.sha256"
  if ! (cd "$RUN/downloads" && sha256sum -c --status "$ARCHIVE.sha256" 2>/dev/null); then
    say "Downloading the engine ($KIND)"
    curl -fL --progress-bar -o "$RUN/downloads/$ARCHIVE" "$RELEASE/$ARCHIVE"
    (cd "$RUN/downloads" && sha256sum -c "$ARCHIVE.sha256")
  fi
done
tar -xzf "$RUN/downloads/skippy-$VERSION-linux-x86_64-cpu.tar.gz" -C "$RUN/engine-cpu"

MODEL=$RUN/downloads/qwen3-1.7b-q4_k_m.gguf
if ! echo "$MODEL_SHA  $MODEL" | sha256sum -c --status 2>/dev/null; then
  say "Downloading the model, 1.1 GB"
  TOKEN=$(curl -fsSL "https://auth.docker.io/token?service=registry.docker.io&scope=repository:ai/qwen3:pull" \
    | python3 -c "import json,sys; print(json.load(sys.stdin)['token'])")
  curl -fL --progress-bar -H "Authorization: Bearer $TOKEN" -o "$MODEL" \
    "https://registry-1.docker.io/v2/ai/qwen3/blobs/sha256:$MODEL_SHA"
  echo "$MODEL_SHA  $MODEL" | sha256sum -c
fi

say "Building vorqify, a few minutes the first time"
cargo build --release --locked --bins --examples

say "Testing, about 5 to 10 minutes. The first new computer uses your card"
export SKIPPY=$RUN/engine-cpu/skippy VORQIFY_AGENT=$PWD/target/release/vorqify-agent
export VORQIFY_CARD_ENGINE=$RUN/downloads/skippy-$VERSION-linux-x86_64-cuda12.tar.gz
export VORQIFY_CONTEXT=512   # short conversations need less memory
if python3 -u prototype/join_test.py "$MODEL"; then say "All good."; else say "Something failed. Please send me the output."; exit 1; fi
