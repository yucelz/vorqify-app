#!/bin/bash
# Describes a published model in parts, for one or more numbers of places. Free.
#   bash describe.sh MODEL.gguf URL NAME PARTS CONTEXT EXTRA_MB OUT_FOLDER PLACES...
# MODEL.gguf is the same file that URL has. Needs SKIPPY (the program for the processor),
# ENGINES (the folder with the packed engines) and `cargo build --release --workspace --examples`.
# RELEASE can be another address that has the packed engines.
set -euo pipefail
FILE=$(realpath "$1"); URL=$2 NAME=$3 PARTS=$4 CONTEXT=$5 EXTRA=$6 OUT=$7
shift 7
VERSION=0.80.18
RELEASE=${RELEASE:-https://github.com/Mesh-LLM/skippy/releases/download/v$VERSION}
TOOL=$(dirname "$0")/../../target/release/examples/prepare_model
export SKIPPY_ANALYTICS=0
mkdir -p "$OUT"
WORKERS=()
for ((i = 0; i < PARTS; i++)); do WORKERS+=(--worker "127.0.0.1:$((9400 + i))"); done
BUILDS=()
for KIND in ${KINDS:-cuda12}; do
  PACK=skippy-v$VERSION-linux-x86_64-$KIND.tar.gz
  BUILDS+=(--build "linux-x86_64-$KIND" "$ENGINES/$PACK" "$RELEASE/$PACK")
done
for PLACES in "$@"; do
  PLAN=$OUT/plan-$PLACES
  rm -rf "$PLAN"
  "$SKIPPY" plan-split --model-path "$FILE" --model-id "$NAME" "${WORKERS[@]}" \
    --ctx-size "$CONTEXT" --lanes "$PLACES" --n-gpu-layers 0 --runtime-selection cpu \
    --output-dir "$PLAN" > "$OUT/plan-$PLACES.log"
  "$TOOL" --file "$FILE" --url "$URL" --name "$NAME" --plan "$PLAN" --engine "$VERSION" \
    --extra-memory-mb "$EXTRA" "${BUILDS[@]}" --key "$OUT/maker-key" --out "$OUT/model-$PLACES.json"
done
"$(dirname "$TOOL")/../vorqify-agent" key "$OUT/maker-key" > "$OUT/maker.pub"
