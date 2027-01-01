"""A small web server that can send pieces of files, which Python's own cannot.
Only for this computer, and Docker on it."""
import re
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path


class Files(BaseHTTPRequestHandler):
    folder = None
    cut_after = None   # close every connection after this many bytes, like a bad line
    sent = 0

    def do_GET(self):
        file = self.folder / Path(self.path).name
        if not file.is_file():
            self.send_error(404)
            return
        size = file.stat().st_size
        start, end = 0, size
        if asked := re.fullmatch(r"bytes=(\d+)-(\d+)", self.headers.get("Range", "")):
            start, end = int(asked[1]), int(asked[2]) + 1
            self.send_response(206)
            self.send_header("Content-Range", f"bytes {start}-{end - 1}/{size}")
        else:
            self.send_response(200)
        self.send_header("Content-Length", str(end - start))
        self.end_headers()
        left = min(end - start, self.cut_after or size)
        with file.open("rb") as data:
            data.seek(start)
            try:
                while left > 0:
                    piece = data.read(min(left, 1 << 16))
                    self.wfile.write(piece)
                    Files.sent += len(piece)
                    left -= len(piece)
            except OSError:
                pass   # the other side has stopped
        self.close_connection = True

    def log_message(self, *_):
        pass


def start(folder, port, address="127.0.0.1"):
    Files.folder = Path(folder)
    server = ThreadingHTTPServer((address, port), Files)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server
