#!/bin/bash
# Does the NVIDIA card work inside the lock that keeps vorqify away from your files?
# Takes seconds, and downloads nothing. See README.md.
set -euo pipefail
cd "$(dirname "$0")/../.."
cargo build --release --locked -p vorqify-agent
AGENT=$PWD/target/release/vorqify-agent

read -r -d '' TEST <<'PYTHON' || true
import ctypes, sys
card = ctypes.CDLL("libcuda.so.1")
def do(name, *values):
    if error := getattr(card, name)(*values):
        sys.exit(f"it does not work: {name} says error {error}")
do("cuInit", 0)
device, context, memory = ctypes.c_int(), ctypes.c_void_p(), ctypes.c_uint64()
do("cuDeviceGet", ctypes.byref(device), 0)
do("cuCtxCreate_v2", ctypes.byref(context), 0, device)
size = 256 << 20
do("cuMemAlloc_v2", ctypes.byref(memory), ctypes.c_size_t(size))
do("cuMemsetD8_v2", memory, ctypes.c_ubyte(7), ctypes.c_size_t(size))
back = (ctypes.c_ubyte * 4)()
do("cuMemcpyDtoH_v2", back, memory, ctypes.c_size_t(4))
print("it works" if bytes(back) == bytes([7] * 4) else "it does not work: wrong result")
PYTHON

CHECK=(/usr/bin/python3 -I -c "$TEST")
echo -n "Without the lock: "; "${CHECK[@]}" || true
echo -n "Inside the lock:  "
# The guard ends when its input closes, so it gets one that stays open.
exec 9<> <(:)
inside() { "$AGENT" guard "$@" "${CHECK[@]}" 2>&1 <&9 | tail -n 1 || true; }
RESULT=$(inside)
echo "$RESULT"
if [ "$RESULT" = "it works" ]; then
  # If this works too, we can close one more door.
  echo "Inside a smaller lock, without shared memory: $(inside --shared-memory none)"
  exit
fi

echo "To find out why, with one part of the lock open at a time:"
echo "  all files open:             $(inside --change /)"
echo "  all local connections open: $(inside --sockets any)"
echo "  both open:                  $(inside --change / --sockets any)"
if command -v strace > /dev/null; then
  for OPEN in "" "--change / --sockets any"; do
    echo "What the system refused (${OPEN:-the normal lock}):"
    # shellcheck disable=SC2086
    strace -f "$AGENT" guard $OPEN "${CHECK[@]}" 2>&1 <&9 \
      | grep -E "EACCES|EPERM" | cut -c1-200 | sed "s/^\[pid *[0-9]*\] //" | sort | uniq -c \
      | tail -n 30 || true
  done
else
  echo "Please run this, and then this test again: sudo apt install -y strace"
fi
exit 1
