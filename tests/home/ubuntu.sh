#!/bin/bash
# Test the connection between this Ubuntu computer and an Intel MacBook.
# Free. Run it on the Ubuntu computer, then follow what it says. See README.md.
set -euo pipefail
cd "$(dirname "$0")/../.."

VERSION=v0.80.18
ARCHIVE=skippy-$VERSION-linux-x86_64-cpu.tar.gz
RELEASE=https://github.com/Mesh-LLM/skippy/releases/download/$VERSION
MODEL_SHA=ed5fa30c487b282ec156c29062f1222e5c20875a944ac98289dbd242e947f747   # SmolLM2 135M, 105 MB
RUN=$PWD/prototype/run
export SKIPPY_ANALYTICS=0

# With our own relay: `bash tests/home/ubuntu.sh RELAY KEY`, as rent.py prints it. KEY is the
# fingerprint of the relay's public key, so nobody else can pretend to be the relay.
if [ $# = 2 ]; then
  mkdir -p "$RUN"
  RELAY=$1
  PLACE=${RELAY#https://}
  openssl s_client -connect "${PLACE%%\?*}" < /dev/null 2> /dev/null | openssl x509 > "$RUN/relay.pem" \
    || { echo "Cannot reach the relay. Is the machine still there?"; exit 1; }
  KEY=$(openssl x509 -in "$RUN/relay.pem" -pubkey -noout | openssl pkey -pubin -outform DER | sha256sum | cut -c1-64)
  if [ "$KEY" != "$2" ]; then echo "This is not our relay, so the test stops."; exit 1; fi
  echo "The relay is there, and it is ours"
fi

say() { echo; echo "[$(date +%H:%M:%S)] $*"; }
trap 'echo "The script stopped at line $LINENO: $BASH_COMMAND"' ERR

# the programs we need, and how to get them
for need in "cc:sudo apt install -y build-essential" "curl:sudo apt install -y curl" \
            "cargo:curl -fsS https://sh.rustup.rs | sh -s -- -y && source ~/.cargo/env"; do
  if ! command -v "${need%%:*}" > /dev/null; then
    echo "First run this, then start again:"
    echo "    ${need#*:}"
    exit 1
  fi
done

mkdir -p "$RUN/downloads" "$RUN/engine-cpu"
if [ ! -x "$RUN/engine-cpu/skippy" ]; then
  say "1 of 4: downloading the engine"
  curl -fL --progress-bar -o "$RUN/downloads/$ARCHIVE" "$RELEASE/$ARCHIVE"
  curl -fsSL -o "$RUN/downloads/$ARCHIVE.sha256" "$RELEASE/$ARCHIVE.sha256"
  (cd "$RUN/downloads" && sha256sum -c "$ARCHIVE.sha256")
  tar -xzf "$RUN/downloads/$ARCHIVE" -C "$RUN/engine-cpu"
fi

MODEL=$RUN/downloads/smol135.gguf
if ! echo "$MODEL_SHA  $MODEL" | sha256sum -c --status 2>/dev/null; then
  say "2 of 4: downloading a tiny model"
  TOKEN=$(curl -fsSL "https://auth.docker.io/token?service=registry.docker.io&scope=repository:ai/smollm2:pull" \
    | python3 -c "import json,sys; print(json.load(sys.stdin)['token'])")
  curl -fL --progress-bar -H "Authorization: Bearer $TOKEN" -o "$MODEL" \
    "https://registry-1.docker.io/v2/ai/smollm2/blobs/sha256:$MODEL_SHA"
  echo "$MODEL_SHA  $MODEL" | sha256sum -c
fi

say "3 of 4: building vorqify, a few minutes the first time"
cargo build --release --locked -p vorqify-agent

say "4 of 4: testing. To stop, press Ctrl+C"
export SKIPPY=${SKIPPY:-$RUN/engine-cpu/skippy}
export VORQIFY_AGENT=$PWD/target/release/vorqify-agent
if [ -n "${RELAY:-}" ]; then export RELAY SSL_CERT_FILE=$RUN/relay.pem; fi
exec python3 -u tests/home/home_test.py "$MODEL"
