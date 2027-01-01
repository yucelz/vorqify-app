#!/bin/bash
# Test the split engine on this Ubuntu computer's NVIDIA card. Free, about 10 minutes.
# It downloads the released engine and a small model into the `run` folder, checks
# their fingerprints, and runs gpu_check.py. Nothing is installed.
# To remove everything afterwards, delete the `run` folder.
set -euo pipefail
cd "$(dirname "$0")"

VERSION=v0.80.18
ARCHIVE=skippy-$VERSION-linux-x86_64-cuda12.tar.gz
RELEASE=https://github.com/Mesh-LLM/skippy/releases/download/$VERSION
MODEL_SHA=b139949c5bd74937ad8ed8c8cf3d9ffb1e99c866c823204dc42c0d91fa181897   # Qwen3 1.7B, 1.1 GB
export SKIPPY_ANALYTICS=0

say() { echo; echo "[$(date +%H:%M:%S)] $*"; }
# whatever happens, leave no engine behind on the GPU
trap 'python3 cluster.py down' EXIT
trap 'echo "Stopped"; exit 1' INT TERM HUP
trap 'echo "The script stopped at line $LINENO: $BASH_COMMAND"' ERR

say "Starting. Your card:"
if ! command -v nvidia-smi > /dev/null; then
  echo "No NVIDIA driver found: the nvidia-smi command is missing."
  exit 1
fi

nvidia-smi --query-gpu=name,memory.total,driver_version --format=csv,noheader

# the released engine needs Ubuntu 24.04 or newer
GLIBC=$(getconf GNU_LIBC_VERSION)
GLIBC=${GLIBC#glibc }
if [ "${GLIBC%%.*}" -lt 2 ] || [ "${GLIBC#*.}" -lt 39 ]; then
  echo "This Ubuntu is too old for the released engine. It needs 24.04 or newer."
  exit 1
fi

mkdir -p run/downloads run/engine

if [ ! -x run/engine/skippy ]; then
  say "1 of 4: downloading the engine"
  curl -fL --progress-bar -o "run/downloads/$ARCHIVE" "$RELEASE/$ARCHIVE"
  curl -fsSL -o "run/downloads/$ARCHIVE.sha256" "$RELEASE/$ARCHIVE.sha256"
  (cd run/downloads && sha256sum -c "$ARCHIVE.sha256")
  tar -xzf "run/downloads/$ARCHIVE" -C run/engine
fi

MODEL=$PWD/run/downloads/qwen3-1.7b-q4_k_m.gguf
if ! echo "$MODEL_SHA  $MODEL" | sha256sum -c --status 2>/dev/null; then
  say "2 of 4: downloading the model, 1.1 GB"
  TOKEN=$(curl -fsSL "https://auth.docker.io/token?service=registry.docker.io&scope=repository:ai/qwen3:pull" \
    | python3 -c "import json,sys; print(json.load(sys.stdin)['token'])")
  curl -fL --progress-bar -H "Authorization: Bearer $TOKEN" -o "$MODEL" \
    "https://registry-1.docker.io/v2/ai/qwen3/blobs/sha256:$MODEL_SHA"
  echo "$MODEL_SHA  $MODEL" | sha256sum -c
fi

export SKIPPY=$PWD/run/engine/skippy
say "3 of 4: checking the engine and the card, at most 1 minute"
"$SKIPPY" --version
timeout 60 "$SKIPPY" doctor > run/doctor.txt 2>&1 || echo "The check did not finish. Details are in run/doctor.txt"

say "4 of 4: testing, about 5 minutes. To stop, press Ctrl+C"
python3 -u gpu_check.py "$MODEL" 2>&1 | tee run/gpu_check.txt
