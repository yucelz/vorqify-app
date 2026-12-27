"""Download one large file in many parallel pieces: pget.py URL OUT [STREAMS]"""
import os, sys, time, urllib.request as U
from concurrent.futures import ThreadPoolExecutor
def pget(url, out, streams=16, piece=32 << 20):
    r = U.urlopen(U.Request(url, headers={"Range": "bytes=0-0"}), timeout=60); size = int(r.headers["Content-Range"].split("/")[1])
    fd = os.open(out, os.O_RDWR | os.O_CREAT); os.truncate(out, size)
    def one(a):
        end = min(a + piece, size) - 1
        for n in range(12):
            try:
                pos = a
                with U.urlopen(U.Request(url, headers={"Range": f"bytes={a}-{end}"}), timeout=60) as r:
                    if r.status != 206: raise OSError("no range support")
                    while b := r.read(1 << 20): os.pwrite(fd, b, pos); pos += len(b)
                if pos != end + 1: raise OSError("short piece")
                return
            except Exception as e: err = e; time.sleep(1 + n)
        raise err
    with ThreadPoolExecutor(streams) as p: list(p.map(one, range(0, size, piece)))
    os.close(fd); return size
if __name__ == "__main__":
    t = time.time(); n = pget(sys.argv[1], sys.argv[2], int(sys.argv[3]) if len(sys.argv) > 3 else 16); print("got %.2f GB in %.0f s" % (n / 1e9, time.time() - t))
