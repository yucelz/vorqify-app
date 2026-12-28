#!/bin/bash
# Runs in the Linux container on the MacBook: one engine and its router.
cd /test
export SKIPPY_ANALYTICS=0 LD_LIBRARY_PATH=/test/engine
if [ -f relay.pem ]; then export SSL_CERT_FILE=/test/relay.pem; fi

# The engine expects these from the system, and this small Linux does not have them.
echo "Adding three system libraries, about a minute"
apt-get update -qq && apt-get install -y -qq libgomp1 libnuma1 libatomic1 > /dev/null 2>&1
find engine -type f \( -name "*.so*" -o -name skippy \) -exec ldd {} + 2>/dev/null \
  | grep "not found" | sort -u | sed "s/^/Still missing:/"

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
