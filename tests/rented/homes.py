"""Made-up homes on one Linux computer, each behind its own router. For root.

Every home has one computer with the address 192.168.1.2, and a router that hides it, like
real ones do. The "internet" between them is this computer, at 11.77.0.1. Each packet needs
10 ms from a home to the internet.

- `usual`: a router as most homes have it. It keeps the number of a port.
- `strict`: a new port for each other side, as in many mobile and company networks.
- `no-udp`: a router that lets no UDP out.

With VQ_LIKE_SERVERS=1 the routers also look at packets that nobody has asked for, like the
Linux servers of rented cards. Then the port of a home changes, and no direct way is found.
"""
import os
import subprocess
from pathlib import Path

INTERNET = "11.77.0.1"


def run(command):
    subprocess.run(command.split(), check=True)


def make(kinds, hosts):
    """`hosts` is what each home reads as /etc/hosts. Gives the start of a command per home."""
    remove(len(kinds))
    run("ip link add vq-net type bridge")
    run(f"ip addr add {INTERNET}/24 dev vq-net")
    run("ip link set vq-net up")
    for n, kind in enumerate(kinds, 1):
        router, home = f"vq-router{n}", f"vq-home{n}"
        for space in (router, home):
            run(f"ip netns add {space}")
            run(f"ip -n {space} link set lo up")
        run(f"ip link add vq-out{n} type veth peer name wan netns {router}")
        run(f"ip link set vq-out{n} master vq-net up")
        run(f"ip -n {router} addr add 11.77.0.{n + 10}/24 dev wan")
        run(f"ip -n {router} link add lan type veth peer name lan netns {home}")
        run(f"ip -n {router} addr add 192.168.1.1/24 dev lan")
        run(f"ip -n {home} addr add 192.168.1.2/24 dev lan")
        for space, device in ((router, "wan"), (router, "lan"), (home, "lan")):
            run(f"ip -n {space} link set {device} up")
        run(f"ip -n {home} route add default via 192.168.1.1")
        inside = f"ip netns exec {router}"
        run(f"{inside} sysctl -qw net.ipv4.ip_forward=1")
        new_port = " --random-fully" if kind == "strict" else ""
        run(f"{inside} iptables -t nat -A POSTROUTING -o wan -j MASQUERADE{new_port}")
        # Nothing comes in unless somebody inside has asked for it.
        run(f"{inside} iptables -P FORWARD DROP")
        run(f"{inside} iptables -A FORWARD -m conntrack --ctstate ESTABLISHED,RELATED -j ACCEPT")
        if kind == "no-udp":
            run(f"{inside} iptables -A FORWARD -p udp -j DROP")
        run(f"{inside} iptables -A FORWARD -i lan -j ACCEPT")
        if not os.environ.get("VQ_LIKE_SERVERS"):
            run(f"{inside} iptables -A INPUT -i wan -m conntrack --ctstate NEW -j DROP")
        if subprocess.run(f"ip netns exec {router} tc qdisc add dev wan root netem delay 10ms".split(),
                          stderr=subprocess.DEVNULL).returncode:
            print("This computer can't make the network slower, so it has no delay")
        files = Path("/etc/netns") / home      # `ip netns exec` puts them over those in /etc
        files.mkdir(parents=True, exist_ok=True)
        (files / "hosts").write_text(hosts)
        (files / "resolv.conf").write_text("")
    return [["ip", "netns", "exec", f"vq-home{n}"] for n in range(1, len(kinds) + 1)]


def remove(count):
    for n in range(1, count + 1):
        for space in (f"vq-home{n}", f"vq-router{n}"):
            subprocess.run(["ip", "netns", "del", space], stderr=subprocess.DEVNULL)
        folder = Path(f"/etc/netns/vq-home{n}")
        for file in ("hosts", "resolv.conf"):
            (folder / file).unlink(missing_ok=True)
        if folder.exists():
            folder.rmdir()
    subprocess.run(["ip", "link", "del", "vq-net"], stderr=subprocess.DEVNULL)
