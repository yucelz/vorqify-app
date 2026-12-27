#!/bin/bash
# Runs a small coding model on this computer, for trying the VS Code extension.
# Free. It uses the processor. Your NVIDIA card joins when you press Share my GPU. See README.md.
set -euo pipefail
cd "$(dirname "$0")/../.."

VERSION=v0.80.18
RELEASE=https://github.com/Mesh-LLM/skippy/releases/download/$VERSION
MODEL_SHA=b139949c5bd74937ad8ed8c8cf3d9ffb1e99c866c823204dc42c0d91fa181897   # Qwen3 1.7B, 1.1 GB
RUN=$PWD/prototype/run
export SKIPPY_ANALYTICS=0

say() { echo; echo "[$(date +%H:%M:%S)] $*"; }
trap 'echo "The script stopped at line $LINENO: $BASH_COMMAND"' ERR

for need in "cc:sudo apt install -y build-essential" "curl:sudo apt install -y curl" \
            "cargo:curl -fsS https://sh.rustup.rs | sh -s -- -y && source ~/.cargo/env"; do
  if ! command -v "${need%%:*}" > /dev/null; then
    echo "First run this, then start again:"
    echo "    ${need#*:}"
    exit 1
  fi
done

# vorqify-server runs in Docker, and reaches this computer through this address
VORQIFY_ADDRESS=$(ip -4 -o addr show docker0 2>/dev/null | awk '{sub("/.*", "", $4); print $4; exit}' || true)
export VORQIFY_ADDRESS
if [ -z "$VORQIFY_ADDRESS" ]; then
  say "Docker is not running. Start vorqify-server first (step 1), then start this again"
  exit 1
fi
if grep -qs '^ENABLED=yes' /etc/ufw/ufw.conf; then
  say "This computer's firewall is on. If VS Code says that no computer can answer, run this once:"
  echo "    sudo ufw allow in proto tcp from 172.16.0.0/12 to $VORQIFY_ADDRESS port 9200,9210"
fi

# The processor runs our three test computers. The card's engine is for Share my GPU.
KINDS=cpu
if command -v nvidia-smi > /dev/null; then KINDS="cpu cuda12"; fi
mkdir -p "$RUN/downloads" "$RUN/engine-cpu"
for KIND in $KINDS; do
  ARCHIVE=skippy-$VERSION-linux-x86_64-$KIND.tar.gz
  if ! (cd "$RUN/downloads" && sha256sum -c --status "$ARCHIVE.sha256" 2>/dev/null); then
    say "Downloading the engine ($KIND)"
    curl -fL --progress-bar -o "$RUN/downloads/$ARCHIVE" "$RELEASE/$ARCHIVE"
    curl -fsSL -o "$RUN/downloads/$ARCHIVE.sha256" "$RELEASE/$ARCHIVE.sha256"
    (cd "$RUN/downloads" && sha256sum -c "$ARCHIVE.sha256")
  fi
  export "VORQIFY_ENGINE_$KIND=$RUN/downloads/$ARCHIVE"
done
[ -x "$RUN/engine-cpu/skippy" ] || tar -xzf "$VORQIFY_ENGINE_cpu" -C "$RUN/engine-cpu"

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
cargo build --release --locked -p vorqify-agent
cargo build --release --locked -p vorqify-model --example prepare_model

say "Loading the model"
export SKIPPY=$RUN/engine-cpu/skippy VORQIFY_AGENT=$PWD/target/release/vorqify-agent
exec python3 -u tests/local/model.py "$MODEL" "Qwen3 1.7B"
