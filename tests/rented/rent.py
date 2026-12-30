#!/usr/bin/env python3
"""Rents the machines for the test with 6 cards on Vast.ai, and deletes them.

    python3 rent.py offers                  the cards we would take now, and the price. Free
    python3 rent.py server FOLDER           rents the small machine. COSTS MONEY
    python3 rent.py cards COUNT             rents cards, one first and then the others. COSTS MONEY
    python3 rent.py update FOLDER           new code for the server, which starts again
    python3 rent.py restart NAME            the same for a card, after the server is ready
    python3 rent.py link                    a new link to its files, if it says that it has none
    python3 rent.py list                    our machines, and what is spent
    python3 rent.py logs NAME [LINES]
    python3 rent.py watch                   deletes what does not start, and stops at the limit
    python3 rent.py delete NAME... | all
    python3 rent.py home                    rents only our relay, for tests/home. COSTS MONEY
    python3 rent.py home-command            what yucelz runs then, on the Ubuntu computer
    python3 rent.py relay ...               any of these for the short test of our own relay
    python3 rent.py muse ...                any of these for the test of a model that thinks

FOLDER has the descriptions made with describe.sh. `offers` needs no key. The others use a
Vast.ai key without billing rights: as a network secret for console.vast.ai, or in the
environment variable VAST_API_KEY. Never write it in a file.

Vast.ai takes at most 32 KB with a machine, and the server needs more. So `server` puts its
files, encrypted, on a branch of the private vorqify-server (BRANCH), and gives the machine
a link that works for a few minutes. Delete that branch after the test.

**The limit.** Before it rents, it adds up the most that all machines can cost until they
delete themselves, with everything already spent. Above LIMIT it refuses. Each machine
starts a timer before anything else, and deletes itself when the time is over, also when
nobody is watching. What the timer can't cover is a machine that never starts: `watch`
deletes those. Keep automatic top-up off, so Vast.ai can never take more than the credit.
"""
import base64
import io
import json
import lzma
import os
import secrets
import subprocess
import sys
import tarfile
import time
import urllib.error
import urllib.request
from pathlib import Path

import certificates

LIMIT = 7.00             # dollars, for everything together
CARD_PRICE = 0.30        # an hour, without the disk
SERVER_PRICE = 0.10
TRAFFIC_PRICE = 10.0     # for 1 TB
MOST_CARDS = 6
CARD_HOURS = 2.0         # then a machine deletes itself
SERVER_HOURS = 2.25
STARTING_HOURS = 0.25    # until the timer runs. Counted, although Vast.ai charges less then
CARD_DISK, SERVER_DISK = 50, 30                     # GB
CARD_DOWN, SERVER_DOWN, UP = 21, 6, 8               # GB
COUNTRIES = "BG CZ ES FR DE PL NL RO HU SK GR IT AT SE FI NO GB BE DK PT CH LT LV EE SI HR IE".split()
MOST_IN_ONE_COUNTRY = 2
IMAGE = "nvidia/cuda:12.8.2-runtime-ubuntu24.04"
SERVER_IMAGE = "ubuntu:24.04"        # the same system as the cards, because it builds their program
RELAY = "https://euc1-1.relay.n0.iroh.link"         # a free public one, for tests
RELAY_VERSION = "1.7.0"  # of `iroh-relay`, for the test of our own relay
RELAY_TEST = False       # see use_relay_test()
MUSE_TEST = False        # see use_muse_test()
PRACTICE_TEST = False    # see use_practice_test()
CARD_KINDS = dict(gpu_ram={"gte": 24000}, gpu_name={"in": ["RTX 3090", "RTX 3090 Ti"]})
LIKELY_HOURS = 2.0       # only to show a price
NODE = "https://nodejs.org/dist/v22.24.0/node-v22.24.0-linux-x64.tar.xz"     # runs the small agent
PORT = 70000             # Vast.ai gives a free port above this, the same inside and outside
BRANCH = os.environ.get("VORQIFY_FILES_BRANCH", "rented-test-files")
HERE = Path(__file__).resolve().parent
APP = HERE.parent.parent
SERVER_CODE = Path(os.environ.get("VORQIFY_SERVER_CODE", APP.parent / "vorqify-server"))
STATE = Path.home() / ".vorqify-rented.json"        # secret: it can steer the test

# The timer comes first, so that it works even if everything after it fails.
TIMER = """( sleep $VQ_TIMER; while true; do curl -s -X DELETE \
-H "Authorization: Bearer $CONTAINER_API_KEY" \
https://console.vast.ai/api/v0/instances/$CONTAINER_ID/; sleep 20; done ) &
"""
START = """
export DEBIAN_FRONTEND=noninteractive SKIPPY_ANALYTICS=0
apt-get update -qq; apt-get install -y -qq curl python3 ca-certificates xz-utils openssl >/dev/null
mkdir -p /vorqify/files /vorqify/build && cd /vorqify
"""
TRUST = """
cat /etc/ssl/certs/ca-certificates.crt ca.pem > trust.pem
export SSL_CERT_FILE=/vorqify/trust.pem VQ_FOLDER=/vorqify
"""
UNPACK = START + """
echo "$VQ_FILES" | base64 -d | tar xJ; unset VQ_FILES
""" + TRUST
# The first link is in VQ_LINK. When it is too old, `rent.py link` puts a new one in the label.
FETCH = START + """
until curl -sfL -m 120 -o package "$VQ_LINK" && openssl enc -d -aes-256-cbc -pbkdf2 \
-pass env:VQ_SECRET -in package -out package.tar.xz && tar xJf package.tar.xz; do
echo "VQ needs a new link"; sleep 15
VQ_LINK=$(curl -s -H "Authorization: Bearer $CONTAINER_API_KEY" \
https://console.vast.ai/api/v0/instances/$CONTAINER_ID/ | \
python3 -c 'import json,sys; print((json.load(sys.stdin).get("instances") or {}).get("label") or "")')
done; echo "VQ has the files"
""" + TRUST
CARD = TIMER + UNPACK + """
apt-get install -y -qq libgomp1 >/dev/null    # the engine needs it, and small systems lack it
echo "$VQ_ADDRESS vorqify.test" >> /etc/hosts
python3 -u card.py
echo "VQ card has ended"; kill %1; VQ_TIMER=5
""" + TIMER + "wait"
# Both parts on one card. They reach each other inside the machine, without an open port.
TWO_ON_A_CARD = """unset VAST_UDP_PORT_70000
for HALF in a b; do VQ_NAME=$VQ_NAME-$HALF VQ_FOLDER=/vorqify/$HALF python3 -u card.py & HALVES="$HALVES $!"; done
wait $HALVES
"""
SERVER = TIMER + FETCH + """
export VQ_SITE=https://vorqify.test:$VAST_TCP_PORT_70000
echo "127.0.0.1 vorqify.test" >> /etc/hosts
apt-get install -y -qq nginx-light postgresql gcc rustc-1.97 cargo-1.97 >/dev/null && echo "VQ installed"
service postgresql start
su postgres -c "psql -qc \\"CREATE USER vorqify PASSWORD 'vorqify'\\" -c 'CREATE DATABASE vorqify OWNER vorqify'"
export PATH=/usr/lib/rust-1.97/bin:$PATH
( cd build/vorqify-app && cargo build --release --locked -q -p vorqify-agent ) 2>&1 | tail -5 | sed 's/^/VQ build /'
( cd build/vorqify-server && cargo build --release --locked -q ) 2>&1 | tail -5 | sed 's/^/VQ build /'
if [ -n "$VQ_RELAY_VERSION" ]; then
cargo install -q --locked --root relay --features server --version $VQ_RELAY_VERSION iroh-relay 2>&1 | tail -5 | sed 's/^/VQ build /'
fi
if [ -n "$VQ_NODE_URL" ]; then
mkdir node && curl -sfL "$VQ_NODE_URL" | tar xJ -C node --strip-components 1 && echo "VQ node $(node/bin/node --version)"
fi
echo "VQ built"
python3 -u $VQ_PROGRAM
sleep infinity"""


# Only the relay, for tests/home. Anybody could use it, but nobody knows its address, and it
# is gone after an hour. It can't read what it passes on.
HOME = TIMER + START + """
apt-get install -y -qq gcc rustc-1.97 cargo-1.97 >/dev/null && echo "VQ installed"
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -days 2 \
-subj "/CN=vorqify test relay" -addext "subjectAltName=IP:${PUBLIC_IPADDR// /}" \
-addext "basicConstraints=critical,CA:FALSE" -keyout default.key -out default.crt 2>/dev/null
export PATH=/usr/lib/rust-1.97/bin:$PATH
cargo install -q --locked --root relay --features server --version $VQ_RELAY_VERSION iroh-relay 2>&1 | tail -5 | sed 's/^/VQ build /'
cat > relay.toml <<END
http_bind_addr = "127.0.0.1:8091"
enable_quic_addr_discovery = true
enable_metrics = false
[tls]
https_bind_addr = "0.0.0.0:$VAST_TCP_PORT_70001"
quic_bind_addr = "0.0.0.0:$VAST_UDP_PORT_70002"
hostname = "${PUBLIC_IPADDR// /}"
cert_mode = "Manual"
cert_dir = "/vorqify"
[limits.client.rx]
bytes_per_second = 1000000
max_burst_bytes = 4000000
END
echo "VQ relay: https://${PUBLIC_IPADDR// /}:$VAST_TCP_PORT_70001?udp=$VAST_UDP_PORT_70002 $(openssl x509 -in default.crt -pubkey -noout | openssl pkey -pubin -outform DER | sha256sum | cut -c1-64)"
relay/bin/iroh-relay --config-path relay.toml 2>&1 | sed 's/^/VQ log /'
sleep infinity"""


def use_relay_test():
    """Our own relay on the small machine, and 4 cheap cards in 4 countries without open ports."""
    global RELAY_TEST, LIMIT, MOST_CARDS, CARD_PRICE, CARD_HOURS, SERVER_HOURS, CARD_DOWN
    global CARD_DISK, MOST_IN_ONE_COUNTRY, STATE, CARD_KINDS, LIKELY_HOURS
    RELAY_TEST, LIKELY_HOURS = True, 0.5
    # It has a tiny model, so any card that is not too old will do.
    CARD_KINDS = dict(gpu_ram={"gte": 7900}, compute_cap={"gte": 750})
    LIMIT = 1.50
    MOST_CARDS, CARD_PRICE, MOST_IN_ONE_COUNTRY = 4, 0.25, 1
    CARD_HOURS, SERVER_HOURS = 1.0, 1.25
    CARD_DISK, CARD_DOWN = 20, 6
    STATE = STATE.with_name(".vorqify-rented-relay.json")


def use_muse_test():
    """3 cards that people have at home, in 3 countries, with one part of the model each."""
    global MUSE_TEST, LIMIT, MOST_CARDS, CARD_PRICE, CARD_DISK, CARD_DOWN, MOST_IN_ONE_COUNTRY
    global STATE, CARD_KINDS
    MUSE_TEST = True
    LIMIT = 2.00
    MOST_CARDS, CARD_PRICE, MOST_IN_ONE_COUNTRY = 3, 0.25, 1
    CARD_DISK, CARD_DOWN = 25, 10
    CARD_KINDS = dict(gpu_ram={"gte": 11500}, gpu_name={"in": ["RTX 3060"]})
    STATE = STATE.with_name(".vorqify-rented-muse.json")


def use_practice_test():
    """One card with the whole model, in two parts, which practises. See practice_server.py."""
    global PRACTICE_TEST, LIMIT, MOST_CARDS, CARD_PRICE, CARD_HOURS, SERVER_HOURS, STATE, CARD
    PRACTICE_TEST = True
    LIMIT = 1.50
    MOST_CARDS, CARD_PRICE = 1, 0.31
    CARD_HOURS, SERVER_HOURS = 2.75, 3.0
    CARD = CARD.replace("python3 -u card.py\n", TWO_ON_A_CARD)
    STATE = STATE.with_name(".vorqify-rented-practice.json")


# ---- Vast.ai

def call(method, path, body=None, host="console.vast.ai"):
    headers = {"Content-Type": "application/json"}
    if host == "console.vast.ai":   # a network secret replaces the zeros on the way
        headers["Authorization"] = f"Bearer {os.environ.get('VAST_API_KEY', '0' * 64)}"
    request = urllib.request.Request(
        f"https://{host}/api/{path}", None if body is None else json.dumps(body).encode(),
        headers, method=method)
    try:
        with urllib.request.urlopen(request, timeout=60) as answer:
            return json.load(answer)
    except urllib.error.HTTPError as error:
        raise SystemExit(f"Vast.ai refuses {method} {path}: {error.code} {error.read()[:400]!r}")


def search(**wishes):
    """Real offers. This needs no key."""
    query = dict(num_gpus={"eq": 1}, rentable={"eq": True}, verified={"eq": True},
                 reliability2={"gte": 0.98}, direct_port_count={"gte": 4},
                 geolocation={"in": COUNTRIES}, inet_down={"gte": 300}, inet_up={"gte": 200},
                 type="ondemand", limit=300, **wishes)
    offers = call("POST", "v0/bundles/", query, "cloud.vast.ai")["offers"]
    # The engine needs AVX. Vast.ai knows who has it, but does not search for it.
    return [o for o in offers if o["has_avx"]
            and max(o["inet_down_cost"], o["inet_up_cost"]) * 1000 <= TRAFFIC_PRICE]


def most(offer, disk, hours, down):
    """What this machine costs if it stays until its timer ends."""
    an_hour = offer["dph_base"] + disk * offer["storage_cost"] / 730
    return (an_hour * (hours + STARTING_HOURS)
            + down * offer["inet_down_cost"] + UP * offer["inet_up_cost"])


def card_offers(taken=()):
    """The cheapest cards: at most two in one country, and never the same machine twice."""
    found = [o for o in search(disk_space={"gte": CARD_DISK}, cuda_max_good={"gte": 12.8}, **CARD_KINDS)
             if o["dph_base"] <= CARD_PRICE]
    found.sort(key=lambda o: most(o, CARD_DISK, CARD_HOURS, CARD_DOWN))
    chosen, places, machines = [], [c for _, c in taken], {m for m, _ in taken}
    for offer in found:
        country = offer["geolocation"].split(",")[-1].strip()
        if offer["machine_id"] in machines or places.count(country) >= MOST_IN_ONE_COUNTRY:
            continue
        machines.add(offer["machine_id"])
        places.append(country)
        chosen.append(offer)
    return chosen


def server_offers():
    found = [o for o in search(disk_space={"gte": SERVER_DISK}, cpu_ram={"gte": 7000},
                               cpu_cores_effective={"gte": 4}) if o["dph_base"] <= SERVER_PRICE]
    return sorted(found, key=lambda o: most(o, SERVER_DISK, SERVER_HOURS, SERVER_DOWN))


# ---- our machines

def load():
    return json.loads(STATE.read_text()) if STATE.exists() else None


def save(state):
    STATE.touch(mode=0o600)
    STATE.write_text(json.dumps(state))


def credit():
    return call("GET", "v0/users/current/")["credit"]


def ours(state):
    """Those of this test which still exist, by name."""
    there = {m["id"]: m for m in call("GET", "v1/instances/")["instances"]}
    return {name: there[m["id"]] for name, m in state["machines"].items() if m["id"] in there}


def check_limit(state, more):
    """Everything already spent, and the most that running and new machines can still cost."""
    now = credit()
    running = ours(state)
    can_cost = sum(m["most"] for name, m in state["machines"].items() if name in running) + more
    # The cost of running machines so far is in both numbers, so this is on the safe side.
    total = state["credit"] - now + can_cost
    print(f"Spent ${state['credit'] - now:.2f}. With the new machines at most ${total:.2f} of ${LIMIT:.2f}")
    if total > LIMIT:
        raise SystemExit("That is over the limit, so nothing is rented")
    if can_cost > now:
        raise SystemExit(f"The credit is only ${now:.2f}, so nothing is rented")


def variables(files, **values):
    return dict(values, VQ_FILES=base64.b64encode(files).decode())


def encrypt(files, secret):
    return subprocess.run(
        ["openssl", "enc", "-aes-256-cbc", "-pbkdf2", "-pass", "env:VQ_SECRET"], input=files,
        env=dict(os.environ, VQ_SECRET=secret), stdout=subprocess.PIPE, check=True).stdout


def git(*what, **more):
    return subprocess.run(["git", "-C", SERVER_CODE, *what], check=True,
                          stdout=subprocess.PIPE, **more).stdout.decode().strip()


def upload(content):
    """The only file on BRANCH. The branch has nothing else, and no history."""
    file = git("hash-object", "-w", "--stdin", input=content)
    tree = git("mktree", input=f"100644 blob {file}\tpackage".encode())
    commit = git("commit-tree", tree, "-m", "Encrypted files for the test with rented cards")
    git("push", "-q", "origin", f"+{commit}:refs/heads/{BRANCH}")


def link():
    """Only for this file, and it stops working after some minutes."""
    project = git("remote", "get-url", "origin").removesuffix(".git").split("/")[-2:]
    return subprocess.run(
        ["gh", "api", f"repos/{'/'.join(project)}/contents/package?ref={BRANCH}",
         "--jq", ".download_url"], check=True, stdout=subprocess.PIPE).stdout.decode().strip()


def update(descriptions):
    """New code on the server, and then on the cards. They keep their files."""
    state = load() or sys.exit("No test is running")
    upload(encrypt(server_files(descriptions), state["secret"]))
    restart("server")
    new_link()


def restart(name):
    state = load() or sys.exit("No test is running")
    state["machines"][name]["started"] = time.time()    # `watch` gives it time again
    save(state)
    call("PUT", f"v0/instances/reboot/{state['machines'][name]['id']}/", {})


def new_link():
    state = load() or sys.exit("No test is running")
    call("PUT", f"v0/instances/{state['machines']['server']['id']}/", dict(label=link()))


def pack(files, folders=()):
    """`files` is name -> text or bytes, `folders` is name -> a folder with code."""
    out = io.BytesIO()
    with tarfile.open(fileobj=out, mode="w") as archive:
        for name, content in files.items():
            content = content.encode() if isinstance(content, str) else content
            entry = tarfile.TarInfo(name)
            entry.size = len(content)
            entry.mode = 0o644 if name.startswith("files/") else 0o600   # nginx reads these
            archive.addfile(entry, io.BytesIO(content))
        for name, folder in folders:
            archive.add(folder, name)
    return lzma.compress(out.getvalue(), preset=9 | lzma.PRESET_EXTREME)


def rent(state, name, offer, disk, hours, down, script, env, image=IMAGE, ports=()):
    cost = most(offer, disk, hours, down)
    check_limit(state, cost)
    env = dict(env, VQ_TIMER=str(int(hours * 3600)), **{f"-p {port}": "1" for port in ports})
    answer = call("PUT", f"v0/asks/{offer['id']}/", dict(
        client_id="me", image=image, env=env, disk=disk, label=f"vorqify-{name}", runtype="args",
        args=["bash", "-c", script], cancel_unavail=True))
    if not answer.get("success"):
        raise SystemExit(f"Vast.ai did not rent it: {answer}")
    state["machines"][name] = dict(
        id=answer["new_contract"], most=cost, rented=time.time(), machine=offer["machine_id"],
        country=offer["geolocation"].split(",")[-1].strip())
    save(state)
    print(f"Rented {name}: {offer['gpu_name']} in {offer['geolocation']}, "
          f"${offer['dph_base']:.3f} an hour, at most ${cost:.2f}", flush=True)


def server_files(descriptions, made=None):
    """`made` is the certificate. An update leaves it out, because the cards know the old one."""
    files = {name: (HERE / name).read_text() for name in ("server.py", "relay_server.py", "muse_server.py", "practice_server.py")}
    if PRACTICE_TEST:
        files["practice.json"] = (descriptions / "practice.json").read_text()
    files["relay.toml"] = (APP / "relay/relay.toml").read_text()
    if made:
        files |= {"ca.pem": made["ca"], "site.pem": made["site"], "site.key": made["key"]}
    for file in descriptions.glob("model-*.json"):
        files[f"files/{file.name}"] = file.read_bytes()
    # Only what is needed to build. The documents of vorqify-server hold private plans.
    code = [(f"build/{project.name}/{part}", project / part)
            for project, parts in ((APP, ("Cargo.toml", "Cargo.lock", "crates")),
                                   (SERVER_CODE, ("Cargo.toml", "Cargo.lock", "src", "migrations")))
            for part in parts]
    if MUSE_TEST:   # the small agent, and what it repairs
        code += [(f"build/{APP.name}/{part}", APP / part) for part in
                 ("extension/src", "extension/package.json", "tests/rented/repairs.ts", "tests/rented/broken")]
    code = [(name.replace(SERVER_CODE.name, "vorqify-server", 1), path) for name, path in code]
    return pack(files, code)


def rent_server(descriptions):
    before = load()
    if before and ours(before):
        raise SystemExit("There is a test already. Delete it first")
    made = certificates.make()
    maker = (descriptions / "maker.pub").read_text().strip()
    places = sorted(int(f.stem.split("-")[1]) for f in descriptions.glob("model-*.json"))
    tiny = places.pop(0) if places[0] < 6 and not PRACTICE_TEST else 0
    if RELAY_TEST and not tiny:
        raise SystemExit("The relay test needs the description of a tiny model")
    # What earlier tries have cost counts for the limit, too. For a new limit, remove STATE.
    state = dict(credit=before["credit"] if before else credit(), secret=secrets.token_hex(16), ca=made["ca"], machines={})
    offers = server_offers()
    if not offers:
        raise SystemExit("No small machine is cheap enough now")
    upload(encrypt(server_files(descriptions, made), state["secret"]))
    env = dict(VQ_LINK=link(), VQ_SECRET=state["secret"], VQ_MAKER_KEY=maker,
               VQ_CARDS=str(MOST_CARDS), VQ_RELAYS=RELAY, VQ_PROGRAM="server.py",
               VQ_MINUTES=str(SERVER_HOURS * 60 - 20), VQ_TRY=str(tiny), VQ_PLACES=",".join(map(str, places)))
    ports = [f"{PORT}:{PORT}"]
    if RELAY_TEST:
        env |= dict(VQ_PROGRAM="relay_server.py", VQ_RELAY_VERSION=RELAY_VERSION)
        ports += [f"{PORT + 1}:{PORT + 1}", f"{PORT + 2}:{PORT + 2}/udp"]    # see relay_server.py
    if MUSE_TEST:
        env |= dict(VQ_PROGRAM="muse_server.py", VQ_NODE_URL=NODE)
    if PRACTICE_TEST:
        env |= dict(VQ_PROGRAM="practice_server.py", VQ_CARDS="2", VQ_PARTS="2", VQ_THINKING="0,2000")
    rent(state, "server", offers[0], SERVER_DISK, SERVER_HOURS, SERVER_DOWN, SERVER, env,
         SERVER_IMAGE, ports)


def rent_home_relay():
    before = load()
    if before and ours(before):
        raise SystemExit("There is a test already. Delete it first")
    offers = server_offers()
    if not offers:
        raise SystemExit("No small machine is cheap enough now")
    state = dict(credit=credit(), machines={})
    rent(state, "server", offers[0], SERVER_DISK, SERVER_HOURS, SERVER_DOWN, HOME,
         dict(VQ_RELAY_VERSION=RELAY_VERSION), SERVER_IMAGE,
         [f"{PORT + 1}:{PORT + 1}", f"{PORT + 2}:{PORT + 2}/udp"])


def home_command():
    said = [line for line in read_log("server") or [] if line.startswith("VQ relay: ")]
    if not said:
        raise SystemExit("The relay is not ready yet")
    address, key = said[-1].split()[2:]     # Vast.ai cuts lines after 512 letters
    print(f"bash tests/home/ubuntu.sh '{address}' {key}")


def site_port(server):
    """Vast.ai chooses the number. With more than one port, only the machine knows which is which."""
    ports = [to[0]["HostPort"] for name, to in (server.get("ports") or {}).items() if name.endswith("/tcp")]
    if len(set(ports)) > 1:
        said = [line.rsplit(":", 1)[1] for line in read_log("server") or [] if " server site: " in line]
        ports = said[-1:]
    return ports[0].strip() if ports else None


def rent_cards(count):
    state = load() or sys.exit("Rent the server first")
    server = ours(state).get("server") or sys.exit("The server is gone")
    port = site_port(server) or sys.exit("The server has not started yet")
    site = f"https://{certificates.NAME}:{port}"
    running = ours(state)
    have = sum(name.startswith("card-") for name in running)
    last = max([int(name.split("-")[1]) for name in state["machines"] if name != "server"], default=0)
    if have + count > MOST_CARDS:
        raise SystemExit(f"At most {MOST_CARDS} cards")
    # Also not next to the server: two machines behind one router may not reach each other.
    taken = [(m["machine"], m["country"]) for m in state["machines"].values()]
    offers = card_offers(taken)
    if len(offers) < count:
        raise SystemExit(f"Only {len(offers)} cards are good and cheap enough now")
    # All together must stay under the limit, before the first one is rented.
    check_limit(state, sum(most(o, CARD_DISK, CARD_HOURS, CARD_DOWN) for o in offers[:count]))
    files = pack({"ca.pem": state["ca"], "card.py": (HERE / "card.py").read_text()})
    for number, offer in enumerate(offers[:count], last + 1):
        env = variables(files, VQ_NAME=f"card-{number}", VQ_SITE=site, VQ_SECRET=state["secret"],
                        VQ_ADDRESS=server["public_ipaddr"].strip())
        rent(state, f"card-{number}", offer, CARD_DISK, CARD_HOURS, CARD_DOWN, CARD, env,
             ports=[] if RELAY_TEST else [f"{PORT}:{PORT}/udp"])


def show():
    state = load() or sys.exit("No test is running")
    there = ours(state)
    for name, m in there.items():
        print(f"{name:8} {m['id']} {m.get('actual_status')} {m.get('gpu_name')} "
              f"{m.get('geolocation')} ${m.get('dph_total') or 0:.3f}/h {(m.get('status_msg') or '')[:100]}")
    print(f"{len(there)} machines. Spent ${state['credit'] - credit():.2f} of ${LIMIT:.2f}")
    others = [m["id"] for m in call("GET", "v1/instances/")["instances"]
              if m["id"] not in {t["id"] for t in there.values()}]
    if others:
        print("Not from this test:", *others)


def read_log(name):
    """The lines of our programs, or None if there are none yet."""
    state = load() or sys.exit("No test is running")
    url = call("PUT", f"v0/instances/request_logs/{state['machines'][name]['id']}/",
               dict(tail="4000", filter="VQ")).get("result_url")
    for _ in range(20):
        time.sleep(1)
        try:
            with urllib.request.urlopen(url, timeout=30) as answer:
                return answer.read().decode(errors="replace").splitlines()
        except urllib.error.HTTPError:
            pass
    return None


def logs(name, lines="60"):
    print("\n".join((read_log(name) or ["No log yet"])[-int(lines):]))


def delete(names):
    state = load() or sys.exit("No test is running")
    names = list(state["machines"]) if names == ["all"] else names
    for _ in range(5):
        there = ours(state)
        left = [name for name in names if name in there]
        if not left:
            print("Deleted:", *names)
            return
        for name in left:
            call("DELETE", f"v0/instances/{there[name]['id']}/", {})
        time.sleep(5)
    raise SystemExit(f"STILL THERE: {left}. Delete them on https://cloud.vast.ai/instances/")


def watch():
    """Until no machine is left."""
    while True:
        state = load()
        there = ours(state)
        spent = state["credit"] - credit()
        print(time.strftime("%H:%M:%S"), f"{len(there)} machines, ${spent:.2f} spent", flush=True)
        if not there:
            return
        if spent > LIMIT - 0.25:
            print("Close to the limit, so everything is deleted")
            delete(["all"])
        for name, m in there.items():
            waited = time.time() - state["machines"][name]["rented"]
            hours = SERVER_HOURS if name == "server" else CARD_HOURS
            if waited > (hours + STARTING_HOURS) * 3600:    # a restart begins its timer again
                print(name, "is too old, so it is deleted")
                delete([name])
            since = time.time() - state["machines"][name].get("started", 0)
            if m.get("actual_status") != "running" and min(waited, since) > STARTING_HOURS * 3600:
                print(name, "does not start, so it is deleted")
                delete([name])
        time.sleep(60)


def offers():
    cards = card_offers()[:MOST_CARDS]
    small = server_offers()[:1]
    total = [0, 0]
    for offer, disk, hours, down in ([(o, CARD_DISK, CARD_HOURS, CARD_DOWN) for o in cards]
                                     + [(o, SERVER_DISK, SERVER_HOURS, SERVER_DOWN) for o in small]):
        cost = most(offer, disk, hours, down)
        likely = most(offer, disk, LIKELY_HOURS, down)   # and 0.25 for the start
        total = [total[0] + likely, total[1] + cost]
        print(f"{offer['gpu_name']:12} {offer['geolocation']:20} ${offer['dph_base']:.3f} an hour, "
              f"likely ${likely:.2f}, at most ${cost:.2f}, "
              f"{offer['inet_down']:.0f}/{offer['inet_up']:.0f} Mbit/s")
    print(f"{len(cards)} cards and {len(small)} server: likely ${total[0]:.2f}, "
          f"at most ${total[1]:.2f}. The limit is ${LIMIT:.2f}")


if __name__ == "__main__":
    if sys.argv[1:2] == ["relay"]:
        del sys.argv[1]
        use_relay_test()
    elif sys.argv[1:2] == ["muse"]:
        del sys.argv[1]
        use_muse_test()
    elif sys.argv[1:2] == ["practice"]:
        del sys.argv[1]
        use_practice_test()
    match sys.argv[1:]:
        case ["offers"]:
            offers()
        case ["server", folder]:
            rent_server(Path(folder).resolve())
        case ["home"]:
            rent_home_relay()
        case ["home-command"]:
            home_command()
        case ["cards", count]:
            rent_cards(int(count))
        case ["update", folder]:
            update(Path(folder).resolve())
        case ["restart", name]:
            restart(name)
        case ["link"]:
            new_link()
        case ["list"]:
            show()
        case ["logs", name, *lines]:
            logs(name, *lines)
        case ["watch"]:
            watch()
        case ["delete", *names] if names:
            delete(names)
        case _:
            sys.exit(__doc__)
