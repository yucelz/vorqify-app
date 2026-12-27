#!/usr/bin/env python3
"""Runs on each rented machine (standard library only). Everything it prints starts with VQ.
Settings come from environment variables: ROLE a|b|c|solo, OWNER_KEY_B64, OWNER_ID, JOIN,
MAX_HOURS, SKIP_TINY=1 to go straight to the 80B, and LOCAL=1 for a free rehearsal on one computer.
Machine a asks the questions. The machine's label tells it what to do next, see README.md."""
import base64, json, os, statistics, subprocess, threading, time, urllib.error, urllib.request as U
from concurrent.futures import ThreadPoolExecutor
E = os.environ
LOCAL, ROLE = E.get("LOCAL") == "1", E["ROLE"]
HOME = E.get("NODE_HOME", "/root"); BIN = E.get("MESH_BIN", "/opt/mesh-bundle/mesh-llm")
API, CON = int(E.get("API", 9337)), int(E.get("CON", 3131))
QUIC = E.get("QUIC") or E.get("VAST_UDP_PORT_70000") or "47101"
TINY, BIG = E.get("TINY", "/opt/tiny.gguf"), E.get("BIG", "/opt/big/q-00001-of-00004.gguf")
VAST = "https://console.vast.ai/api/v0/instances/%s/" % E.get("CONTAINER_ID", "0")
T0 = time.time()
def log(*a): print("VQ", ROLE, "%.0fs" % (time.time() - T0), *a, flush=True)
def get(url, body=None, headers=None, timeout=60, method=None):
    h = {"Content-Type": "application/json", **(headers or {})}
    r = U.Request(url, json.dumps(body).encode() if body is not None else None, h, method=method)
    return json.load(U.urlopen(r, timeout=timeout))
def vast(method="GET", body=None):
    return get(VAST, body, {"Authorization": "Bearer " + E.get("CONTAINER_API_KEY", "")}, method=method)
def destroy_self():
    while True:
        try: log("deleting myself", vast("DELETE", {}))
        except Exception as e: log("delete failed, retrying", e)
        time.sleep(20)
def fuse():
    time.sleep(float(E.get("MAX_HOURS", 6)) * 3600); destroy_self()
def label():
    """The controller steers a machine by changing its label at Vast.ai."""
    if LOCAL:
        try: return open(E["LABEL_FILE"]).read().strip()
        except OSError: return ""
    try: d = vast(); return (d.get("instances") or d).get("label") or ""
    except Exception as e: log("label read failed", e); return ""
def wait_label(word):
    log("waiting for", word)
    while word not in label().split("+"): time.sleep(3 if LOCAL else 15)
proc = None
def mesh(model, extra=()):
    global proc
    stop(); cmd = [BIN, "serve", *([] if ROLE == "solo" else ["--split"]), "--gguf", model, "--headless", "--port", str(API), "--console", str(CON),
        "--bind-port", QUIC, "--name", ROLE, "--owner-key", HOME + "/.mesh-llm/owner-keystore.json", "--owner-required",
        "--trust-policy", "allowlist", "--trust-owner", E["OWNER_ID"], *extra]
    if E.get("JOIN"): cmd += ["--join", E["JOIN"]]
    if LOCAL: cmd += ["--bind-ip", "127.0.0.1", "--mesh-discovery-mode", "mdns", "--max-vram", "1.2"]
    proc = subprocess.Popen(cmd, env={**E, "HOME": HOME}, stdout=open(HOME + "/mesh.log", "a"), stderr=subprocess.STDOUT)
def stop():
    if proc and proc.poll() is None:
        proc.terminate()
        try: proc.wait(30)
        except subprocess.TimeoutExpired: proc.kill()
def tail(n=6):
    for l in [l for l in open(HOME + "/mesh.log", errors="replace") if "event_system" not in l and "RTT" not in l and "model listing" not in l][-n:]: log("mesh:", l.strip()[:400])
def paths():
    seen = {l.strip()[:120] for l in open(HOME + "/mesh.log", errors="replace") if "RTT" in l}
    for l in sorted(seen)[-12:]: log("path:", l)
def ready(minutes):
    end = time.time() + minutes * 60; note = time.time() + 60
    while time.time() < end:
        try:
            ids = [m["id"] for m in get(f"http://127.0.0.1:{API}/v1/models", timeout=5)["data"] if m["id"] != "mesh"]
            if ids: return ids[0]
        except Exception: pass
        if proc.poll() is not None: log("mesh stopped with code", proc.returncode); break
        if time.time() > note: tail(2); note = time.time() + 60
        time.sleep(2)
    tail(12); return None
def gpu_meter():
    """Average GPU use, printed every 10 s so it can be matched with the tests by time."""
    try: p = subprocess.Popen(["nvidia-smi", "--query-gpu=utilization.gpu,memory.used", "--format=csv,noheader,nounits", "-l", "1"], stdout=subprocess.PIPE, text=True)
    except OSError: return
    buf = []
    for l in p.stdout:
        buf.append([float(x) for x in l.split(",")])
        if len(buf) == 10: log("gpu", "utc", int(time.time()), "busy%", round(statistics.mean(b[0] for b in buf)), "MB", int(buf[-1][1])); buf = []
TASK = "Write a Python function that %s. Explain your choices, then add tests."
JOBS = ["merges overlapping intervals", "parses a CSV line with quotes", "finds the longest palindrome", "implements an LRU cache",
        "validates an IPv4 address", "topologically sorts a graph", "formats a duration in words", "computes an edit distance"]
def ask(model, i, tokens, pad=0):
    # A long input gets its own first words, so it is really read; a negative size keeps the same ones, to test reuse.
    text = (f"Note {i}{time.time() if pad > 0 else ''}. " + "The quick brown fox jumps over the lazy dog. " * (abs(pad) // 10)) + TASK % JOBS[i % len(JOBS)]
    body = {"model": model, "messages": [{"role": "user", "content": text}], "max_tokens": tokens, "temperature": 0,
            "stream": True, "stream_options": {"include_usage": True}}
    r = U.Request(f"http://127.0.0.1:{API}/v1/chat/completions", json.dumps(body).encode(), {"Content-Type": "application/json"})
    t, first, last, n, used, words = time.time(), None, None, 0, None, ""
    for line in U.urlopen(r, timeout=900):
        if not line.startswith(b"data: ") or b"[DONE]" in line: continue
        d = json.loads(line[6:]); used = d.get("usage") or used
        if d.get("error"): raise RuntimeError(str(d["error"])[:200])
        c = (d.get("choices") or [{}])[0].get("delta", {}).get("content")
        if c: last = time.time(); first = first or last; n += 1; words += c
    out = (used or {}).get("completion_tokens", n)
    return dict(first=first - t, end=last - t, out=out, inp=(used or {}).get("prompt_tokens"), speed=(out - 1) / max(last - first, 1e-6), text=words)
def many(model, count, tokens, pad=0, name=""):
    t = time.time(); good, bad = [], []
    def one(i):
        try: good.append(ask(model, i, tokens, pad))
        except urllib.error.HTTPError as e: bad.append(f"{e.code} {e.read()[:300]}")
        except Exception as e: bad.append(repr(e)[:300])
    with ThreadPoolExecutor(count) as p: list(p.map(one, range(count)))
    wall = time.time() - t
    if good:
        log("result", json.dumps(dict(test=name, at_once=count, ok=len(good), failed=len(bad), total_tok_s=round(sum(g["out"] for g in good) / wall, 2),
            each_tok_s=round(statistics.mean(g["speed"] for g in good), 2), first_word_s=round(statistics.mean(g["first"] for g in good), 2),
            tokens_in=good[0]["inp"], tokens_out=sum(g["out"] for g in good), wall_s=round(wall, 1), utc=[int(t), int(time.time())])))
    if bad: log("errors", name, "tokens in ~", pad, bad[:2]); tail(8)
    return good
def bench(model, name, counts, tokens, long_pads=()):
    many(model, 1, 16, name=name + " warm-up")
    for c in counts: g = many(model, c, tokens, name=name)
    for pad in long_pads: many(model, 1, 32, pad, name + " long input")
    if g: log("sample", json.dumps(g[0]["text"][:300]))
def fetch_big():
    os.makedirs(os.path.dirname(BIG), exist_ok=True); t = time.time()
    base = "https://huggingface.co/Qwen/Qwen3-Coder-Next-GGUF/resolve/main/Qwen3-Coder-Next-Q4_K_M/Qwen3-Coder-Next-Q4_K_M-0000%d-of-00004.gguf"
    import pget
    sizes = [pget.pget(base % i, BIG.replace("00001-of", "0000%d-of" % i), 24) for i in range(1, 5)]
    log("download done", sizes, "%.0f s" % (time.time() - t), subprocess.getoutput("du -sh " + os.path.dirname(BIG)))
def main():
    log("up", subprocess.getoutput("nvidia-smi --query-gpu=name,driver_version,memory.total --format=csv,noheader")[:120], "udp", QUIC)
    if not LOCAL: threading.Thread(target=fuse, daemon=True).start(); threading.Thread(target=gpu_meter, daemon=True).start()
    os.makedirs(HOME + "/.mesh-llm", exist_ok=True)
    open(HOME + "/.mesh-llm/owner-keystore.json", "wb").write(base64.b64decode(E["OWNER_KEY_B64"])); os.chmod(HOME + "/.mesh-llm/owner-keystore.json", 0o600)
    subprocess.run([BIN, "analytics", "disable"], env={**E, "HOME": HOME}, capture_output=True)
    if ROLE == "solo":  # first cheap check of one machine: GPU engine, label control, self-delete
        log("runtime", subprocess.getoutput(f"{BIN} runtime list")[-300:]); log("label", label())
        mesh(TINY, ["--ctx-size", "8192", "--parallel", "6"]); m = ready(4); tail(12)
        if m: bench(m, "one GPU, tiny", [1, 6], 64)
        stop()
        wait_label("bye"); destroy_self()
    small = ["--ctx-size", "8192", "--parallel", "6"]
    if E.get("SKIP_TINY") != "1" or ROLE == "a": mesh(TINY, small)
    if ROLE == "a":
        while True:
            try: log("JOIN", get(f"http://127.0.0.1:{CON}/api/status", timeout=5)["token"]); break
            except Exception: time.sleep(1)
        m = None
        if E.get("SKIP_TINY") != "1": wait_label("tiny"); m = ready(10); paths()
        if m: bench(m, "tiny", [1, 2] if LOCAL else [1, 6], 16 if LOCAL else 64)
    if E.get("SKIP_TINY") != "1": wait_label("big")
    stop()
    if not LOCAL: fetch_big()
    big = TINY if LOCAL else BIG
    # Every machine restarts for each setting: restarting only the first left old routes behind in the rehearsal.
    if ROLE != "a":
        now = None; note = time.time(); log("waiting for cfg")
        while "bye" not in (words := label().split("+")):
            new = next((w for w in words if w.startswith("cfg")), now)
            if new != now:  # same settings everywhere: Mesh LLM picks which machine leads, and the leader's settings count
                _, ctx, lanes, strategy, *_ = new.split(":")
                mesh(big, ["--ctx-size", ctx, "--parallel", lanes, "--strategy", strategy]); now = new; log("started for", now)
            if now and time.time() - note > 60: tail(2); note = time.time()  # the leader explains here why a model does not load
            time.sleep(1 if LOCAL else 10)
        paths(); stop()
    else:
        # Settings arrive in the label: cfg<n>:<context>:<lanes>:<strategy>:<questions at once>:<long input sizes>, or "log" to print the engine's log.
        seen = None
        while "bye" not in (words := label().split("+")):
            new = next((w for w in words if w.startswith("cfg")), None)
            if new and new != seen:
                seen = new; name, ctx, lanes, strategy, counts, pads = new.split(":")
                stop(); mesh(big, ["--ctx-size", ctx, "--parallel", lanes, "--strategy", strategy]); t = time.time(); m = ready(25)
                log("loaded", new, bool(m), "%.0f s" % (time.time() - t))
                if m:
                    try: log("stages", [(x.get("layer_start"), x.get("layer_end"), x.get("node_id", "")[:10]) for x in get(f"http://127.0.0.1:{CON}/api/runtime/stages")["stages"]])
                    except Exception as e: log("stages?", e)
                    bench(m, f"{ctx} x{lanes} {strategy}", [int(c) for c in counts.split(",")], 12 if LOCAL else 200, [int(p) for p in pads.split(",") if p]); paths()
                log("finished", name)
            time.sleep(1 if LOCAL else 10)
        log("ALL DONE"); wait_label("bye"); stop()
    if not LOCAL: destroy_self()
main()
