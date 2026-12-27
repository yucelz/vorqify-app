#!/bin/bash
# Runs in the Linux container on the MacBook: one engine and its router.
cd /test
export SKIPPY_ANALYTICS=0 LD_LIBRARY_PATH=/test/engine

if ldd engine/skippy | grep -q "not found"; then
  echo "Adding two system libraries"
  apt-get update -qq && apt-get install -y -qq libgomp1 libstdc++6 > /dev/null
fi

# The router also runs without a working engine. Then we can still test the connection.
(
  cd engine
  while true; do
    ./skippy serve --config /test/part.json --stage-transport binary --max-inflight 6 \
      --threads 4 --threads-batch 4 --prefix-cache off --worker-only > /test/engine.log 2>&1
    echo "The engine ended with code $?. The end of its log:"
    tail -n 5 /test/engine.log
    sleep 5
  done
) &

echo "Ready. Look at the Ubuntu computer now"
exec ./vorqify-agent router --group group.json --config config.json
