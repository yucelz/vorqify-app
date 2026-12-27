#!/usr/bin/env python3
"""Rents, steers and deletes the test machines through Vast.ai's API. The key is added by the
environment (a network secret) or read from VAST_API_KEY. Never write it in a file here.
  control.py list | search | rent ROLE OFFER HOURS [JOIN] | label ID WORDS | logs ID [N] | reboot ID | delete ID... | credit"""
import base64, gzip, json, os, sys, time, urllib.error, urllib.request as U
HERE = os.path.dirname(os.path.abspath(__file__)); API = "https://console.vast.ai/api/v0"
MESH = "https://github.com/Mesh-LLM/mesh-llm/releases/download/v0.81.0/mesh-llm-x86_64-unknown-linux-gnu.tar.gz"
MAX_PRICE, MAX_TB, MAX_MACHINES = 0.30, 6.0, 3
def call(method, path, body=None):
    r = U.Request((API if not path.startswith("/api") else "https://console.vast.ai") + path, json.dumps(body).encode() if body is not None else None,
                  {"Authorization": "Bearer " + os.environ.get("VAST_API_KEY", "0" * 64), "Content-Type": "application/json"}, method=method)
    try: return json.load(U.urlopen(r, timeout=60))
    except urllib.error.HTTPError as e: sys.exit(f"{method} {path}: {e.code} {e.read()[:400]}")
def machines(): return call("GET", "/api/v1/instances/")["instances"]
def show(ms):
    for m in ms: print(m["id"], m.get("label"), m.get("actual_status"), m.get("gpu_name"), m.get("geolocation"), "$%.3f/h" % (m.get("dph_total") or 0), (m.get("status_msg") or "")[:120])
    print(len(ms), "machines")
def offers():
    q = {"gpu_name": {"in": ["RTX 3090", "RTX 3090 Ti"]}, "num_gpus": {"eq": 1}, "rentable": {"eq": True}, "verified": {"eq": True},
         "disk_space": {"gte": 110}, "cuda_max_good": {"gte": 12.8}, "direct_port_count": {"gte": 4}, "type": "ondemand", "limit": 300}
    o = [x for x in call("POST", "/bundles/", q)["offers"] if x["inet_down_cost"] * 1000 <= MAX_TB and x["dph_base"] <= MAX_PRICE]
    return sorted(o, key=lambda x: x["dph_base"] * 4 + 100 * x["storage_cost"] / 730 * 4 + 48.4 * x["inet_down_cost"])
BOOT = r"""set -e; export DEBIAN_FRONTEND=noninteractive
apt-get update -qq; apt-get install -y -qq python3 curl ca-certificates >/dev/null
cd /opt; echo "$NODE_GZ" | base64 -d | gzip -d > node.py; echo "$PGET_GZ" | base64 -d | gzip -d > pget.py; set +e
curl -fsSL --retry 5 -o m.tgz %s && tar xzf m.tgz && echo "VQ boot mesh ok"
T=$(curl -s "https://auth.docker.io/token?service=registry.docker.io&scope=repository:ai/smollm2:pull" | python3 -c "import json,sys;print(json.load(sys.stdin)['token'])")
curl -fsSL --retry 5 -H "Authorization: Bearer $T" -o tiny.gguf https://registry-1.docker.io/v2/ai/smollm2/blobs/sha256:ed5fa30c487b282ec156c29062f1222e5c20875a944ac98289dbd242e947f747 && echo "VQ boot tiny ok"
/opt/mesh-bundle/mesh-llm analytics disable >/dev/null 2>&1
(python3 pget.py https://github.com/Mesh-LLM/skippy/releases/download/v0.80.13/skippy-v0.80.13-linux-x86_64-cuda13.tar.gz rt.tgz 16 && echo "b5e92765ddde846fa56b7519baa4aded52a91ef3032e61d2439c212e3617a6ab  rt.tgz" | sha256sum -c && mkdir -p rt && tar xzf rt.tgz -C rt && rm rt.tgz
 timeout 900 /opt/mesh-bundle/mesh-llm runtime install cuda --bundle-dir /opt/rt/native-runtimes/linux-x86_64-cuda13 </dev/null >/opt/rt.log 2>&1; echo "VQ boot runtime exit $?" >>/opt/rt.log; touch /opt/rt.done) &
while [ ! -e /opt/rt.done ]; do sleep 15; echo "VQ boot installing: $(tr '\r' '\n' </opt/rt.log | tail -1 | cut -c1-160) | $(du -sh /root /tmp | tr '\n' ' ') | $(ps -eo pcpu,etimes,args --sort=-pcpu | sed -n 2,3p | cut -c1-90 | tr '\n' ';')"; done
tr '\r' '\n' </opt/rt.log | tail -4 | sed 's/^/VQ boot /'
python3 -u node.py; sleep 600""" % MESH
# The safety timer starts before anything else, so it works even if the set-up below it fails.
FUSE = r"""( sleep $FUSE_S; while true; do curl -s -X DELETE -H "Authorization: Bearer $CONTAINER_API_KEY" https://console.vast.ai/api/v0/instances/$CONTAINER_ID/; sleep 20; done ) & """
def rent(role, offer, hours, join=""):
    ms = machines(); assert len(ms) < MAX_MACHINES, "already at the machine limit"
    found = [o["id"] for o in offers() if str(o["id"]) == offer or offer in (o["geolocation"] or "")]  # an offer number or a country
    assert found, "offer gone or over the price limits"; offer = found[0]
    key = open(os.path.expanduser("~/vq-owner-keystore.json"), "rb").read(); owner = open(os.path.expanduser("~/vq-owner-id")).read().strip()
    env = {"ROLE": role, "SKIP_TINY": os.environ.get("SKIP_TINY", ""), "MAX_HOURS": hours, "FUSE_S": str(int(float(hours) * 3600 + 300)), "JOIN": join, "OWNER_ID": owner,
           "OWNER_KEY_B64": base64.b64encode(key).decode(), "PGET_GZ": base64.b64encode(gzip.compress(open(HERE + "/pget.py", "rb").read(), 9)).decode(), "NODE_GZ": base64.b64encode(gzip.compress(open(HERE + "/node.py", "rb").read(), 9)).decode(),
           "-p 70000:70000/udp": "1"}
    r = call("PUT", f"/asks/{offer}/", {"client_id": "me", "image": "nvidia/cuda:12.8.2-runtime-ubuntu24.04", "env": env, "disk": 100,
          "label": "vq-" + role, "runtype": "args", "args": ["bash", "-c", FUSE + BOOT], "cancel_unavail": True}); print("rented", r.get("new_contract"), r.get("success"))
def logs(i, n="60"):
    url = call("PUT", f"/instances/request_logs/{i}/", {"tail": "4000", **({} if os.environ.get("ALL") else {"filter": "VQ"})}).get("result_url")
    for _ in range(20):
        time.sleep(1)
        try: return print("\n".join(U.urlopen(url, timeout=30).read().decode(errors="replace").splitlines()[-int(n):]))
        except urllib.error.HTTPError: pass
    print("no logs yet")
def main(cmd="list", *a):
    if cmd == "list": show(machines())
    elif cmd == "credit": u = call("GET", "/users/current/"); print({k: u.get(k) for k in ("credit", "balance", "autobill_threshold", "autobill_amount")})
    elif cmd == "search":
        for x in offers()[:15]: print(x["id"], x["gpu_name"], x["geolocation"], "$%.3f/h" % x["dph_base"], "down $%.1f/TB" % (x["inet_down_cost"] * 1000), "%.0f/%.0f Mbit/s" % (x["inet_down"], x["inet_up"]), "disk %.0f" % x["disk_space"], x["reliability2"])
    elif cmd == "rent": rent(*a)
    elif cmd == "label": print(call("PUT", f"/instances/{a[0]}/", {"label": a[1]}))
    elif cmd == "logs": logs(*a)
    elif cmd == "reboot": print(call("PUT", f"/instances/reboot/{a[0]}/", {}))
    elif cmd == "delete":
        for i in a: print(call("DELETE", f"/instances/{i}/", {}))
        time.sleep(5); show(machines())
main(*sys.argv[1:])
