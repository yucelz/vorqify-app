"""Throwaway certificates, so that the rented machines can recognise our server without a
domain of our own. The secret key of the authority is deleted at once."""
import subprocess
import tempfile
from pathlib import Path

NAME = "vorqify.test"   # `.test` never exists on the internet. Each machine gets it in /etc/hosts
DAYS = "7"


def make():
    """The authority's certificate, and the server's certificate and secret key."""
    def openssl(*words):
        subprocess.run(["openssl", *words], cwd=folder, check=True, capture_output=True)
    with tempfile.TemporaryDirectory() as folder:
        curve = ["-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes"]
        openssl("req", "-x509", *curve, "-keyout", "ca.key", "-out", "ca.pem", "-days", DAYS,
                "-subj", "/CN=vorqify test", "-addext", "keyUsage=critical,keyCertSign")
        openssl("req", *curve, "-keyout", "site.key", "-out", "site.csr", "-subj", f"/CN={NAME}")
        (Path(folder) / "more").write_text(f"subjectAltName=DNS:{NAME}\nbasicConstraints=CA:FALSE\n")
        openssl("x509", "-req", "-in", "site.csr", "-CA", "ca.pem", "-CAkey", "ca.key",
                "-CAcreateserial", "-days", DAYS, "-extfile", "more", "-out", "site.pem")
        read = lambda name: (Path(folder) / name).read_text()
        return dict(ca=read("ca.pem"), site=read("site.pem"), key=read("site.key"))
