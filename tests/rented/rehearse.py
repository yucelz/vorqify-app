"""The whole test with 6 rented cards, for free on one Linux computer.

    python3 rehearse.py FOLDER_WITH_DESCRIPTIONS [PLACES,PLACES]

The same programs run as on the rented machines, with a small model on the processor. The
six computers download their parts from the real download server. Needs nginx, PostgreSQL's
programs, a release build of both projects, and descriptions made with describe.sh.
"""
import os
import shutil
import signal
import subprocess
import sys
import tempfile
from pathlib import Path

import certificates

HERE = Path(__file__).resolve().parent
APP = HERE.parent.parent
PORT, DATABASE_PORT = 8443, 5439
CARDS = 6


def main(descriptions, places):
    if certificates.NAME not in Path("/etc/hosts").read_text():
        sys.exit(f"First add this line to /etc/hosts:\n127.0.0.1 {certificates.NAME}")
    folder = Path(tempfile.mkdtemp(prefix="vorqify-rehearsal-"))
    folder.chmod(0o755)   # PostgreSQL may run as another user
    print("Everything is in", folder, flush=True)
    files = folder / "server" / "files"
    files.mkdir(parents=True)
    for number in places:
        shutil.copy(descriptions / f"model-{number}.json", files)
    made = certificates.make()
    (folder / "server" / "site.pem").write_text(made["site"])
    (folder / "server" / "site.key").write_text(made["key"])
    trust = Path(os.environ.get("SSL_CERT_FILE", "/etc/ssl/certs/ca-certificates.crt"))
    (folder / "trust.pem").write_text(trust.read_text() + made["ca"])
    maker = (descriptions / "maker.pub").read_text().strip()

    data = folder / "database"
    as_user = []
    if os.getuid() == 0:   # PostgreSQL refuses to run as root
        data.mkdir()
        shutil.chown(data, "postgres")
        as_user = ["runuser", "-u", "postgres", "--"]
    programs = max(Path("/usr/lib/postgresql").glob("*/bin"))
    subprocess.run([*as_user, programs / "initdb", "-D", data, "-A", "trust", "-U", "vorqify"],
                   check=True, stdout=subprocess.DEVNULL)
    database = subprocess.Popen([*as_user, programs / "postgres", "-D", data, "-p", str(DATABASE_PORT),
                                 "-k", ""], stderr=open(folder / "database.log", "w"))

    never = f"127.0.0.1,localhost,{certificates.NAME}"
    env = dict(os.environ, VQ_SITE=f"https://{certificates.NAME}:{PORT}", VQ_SECRET="rehearsal",
               VQ_CARDS=str(CARDS), VQ_PLACES=",".join(places), VQ_TRY=os.environ.get("VQ_TRY", "0"), VQ_MAKER_KEY=maker,
               SSL_CERT_FILE=str(folder / "trust.pem"), NO_PROXY=never, no_proxy=never,
               SKIPPY_ANALYTICS="0")
    env.setdefault("VQ_LONG_INPUT", "2000")
    machines = [subprocess.Popen(
        [sys.executable, "-u", HERE / "server.py"], env=dict(
            env, VQ_FOLDER=str(folder / "server"), VQ_PROGRAMS=str(APP / "target/release"),
            VQ_SERVER=os.environ.get("VQ_SERVER") or str(
                APP.parent / "vorqify-server/target/release/vorqify-server"),
            VQ_DATABASE=f"postgres://vorqify@127.0.0.1:{DATABASE_PORT}/postgres"))]
    for number in range(1, CARDS + 1):
        machines.append(subprocess.Popen([sys.executable, "-u", HERE / "card.py"], env=dict(
            env, VQ_NAME=f"card-{number}", VQ_FOLDER=str(folder / f"card-{number}"),
            VQ_PROCESSOR="1")))
    try:
        return machines[0].wait()
    finally:
        for machine in machines:
            machine.send_signal(signal.SIGINT)   # so that each one cleans up behind itself
        for machine in machines:
            try:
                machine.wait(20)
            except subprocess.TimeoutExpired:
                machine.kill()
        database.terminate()


if __name__ == "__main__":
    if len(sys.argv) not in (2, 3):
        sys.exit(__doc__)
    sys.exit(main(Path(sys.argv[1]).resolve(), (sys.argv[2] if len(sys.argv) == 3 else "2,4").split(",")))
