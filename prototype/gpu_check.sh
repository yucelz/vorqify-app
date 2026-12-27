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

# the released engine needs Ubuntu 24.04 or newer
GLIBC=$(ldd --version | head -1 | grep -oE '[0-9]+\.[0-9]+$')
if [ "$(printf '2.39\n%s\n' "$GLIBC" | sort -V | head -1)" != 2.39 ]; then
  echo "This Ubuntu is too old for the released engine. It needs 24.04 or newer."
  exit 1
fi

nvidia-smi --query-gpu=name,memory.total,driver_version --format=csv,noheader
mkdir -p run/downloads run/engine

if [ ! -x run/engine/skippy ]; then
  echo "Downloading the engine"
  curl -fL --progress-bar -o "run/downloads/$ARCHIVE" "$RELEASE/$ARCHIVE"
  curl -fsSL -o "run/downloads/$ARCHIVE.sha256" "$RELEASE/$ARCHIVE.sha256"
  (cd run/downloads && sha256sum -c "$ARCHIVE.sha256")
  tar -xzf "run/downloads/$ARCHIVE" -C run/engine
fi

MODEL=$PWD/run/downloads/qwen3-1.7b-q4_k_m.gguf
if ! echo "$MODEL_SHA  $MODEL" | sha256sum -c --status 2>/dev/null; then
  echo "Downloading the model"
  TOKEN=$(curl -fsSL "https://auth.docker.io/token?service=registry.docker.io&scope=repository:ai/qwen3:pull" \
    | python3 -c "import json,sys; print(json.load(sys.stdin)['token'])")
  curl -fL --progress-bar -H "Authorization: Bearer $TOKEN" -o "$MODEL" \
    "https://registry-1.docker.io/v2/ai/qwen3/blobs/sha256:$MODEL_SHA"
  echo "$MODEL_SHA  $MODEL" | sha256sum -c
fi

export SKIPPY=$PWD/run/engine/skippy
"$SKIPPY" --version
"$SKIPPY" doctor > run/doctor.txt 2>&1 || true
python3 gpu_check.py "$MODEL" 2>&1 | tee run/gpu_check.txt
