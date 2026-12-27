#!/bin/bash
# Free rehearsal of node.py: three "machines" on one computer. See README.md for what /tmp/mesh must hold.
N=$(readlink -f "$(dirname "$0")")/node.py
cd /tmp/mesh; rm -rf r; mkdir -p r/a r/b r/c; for x in a b c; do : > r/label.$x; done
export LOCAL=1 MESH_BIN=$PWD/b/mesh-bundle/mesh-llm TINY=$PWD/smol135.gguf
export OWNER_KEY_B64=$(base64 -w0 h/key/.mesh-llm/owner-keystore.json) OWNER_ID=$(HOME=$PWD/h/key $MESH_BIN auth status 2>&1 | awk '/Owner ID/{print $3}')
LABEL_FILE=$PWD/r/label.a ROLE=a NODE_HOME=$PWD/r/a API=9401 CON=3201 QUIC=47101 python3 $N > r/a.out 2>&1 &
until grep -q JOIN r/a.out; do sleep .5; done; export JOIN=$(awk '/ JOIN /{print $5}' r/a.out)
i=2; for x in b c; do LABEL_FILE=$PWD/r/label.$x ROLE=$x NODE_HOME=$PWD/r/$x API=940$i CON=320$i QUIC=4710$i python3 $N > r/$x.out 2>&1 & i=$((i+1)); done
say() { for x in $1; do echo "$2" > r/label.$x; done; }
say "a" tiny; until grep -q "waiting for big" r/a.out; do sleep 1; done; say "a b c" big
until grep -q "waiting for cfg" r/b.out && grep -q "waiting for cfg" r/c.out; do sleep 1; done
for k in 0 1; do
  C=cfg$k:8192:6:balanced:1,2:300
  say "b c" $C; until grep -q "started for cfg$k" r/b.out && grep -q "started for cfg$k" r/c.out; do sleep 1; done  # b and c first
  say a $C; until grep -q "finished cfg$k" r/a.out; do sleep 1; done
done
say "a b c" bye; wait
