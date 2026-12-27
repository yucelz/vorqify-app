"""A small model that answers the VS Code extension, on this computer only.

Started by start.sh. The model is split into 3 parts. Each part has its own engine and
its own router, so a question travels like it will between members' computers:

    VS Code -> vorqify-server -> stand-in server -> part 1 -> part 2 -> part 3

vorqify-server checks who asks and counts the questions. The stand-in server gives
the question to a computer. Later, vorqify-server does that too.
"""
import os
import signal
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE.parent.parent / "prototype"), str(HERE.parent)]
CONTEXT = 8192   # tokens for one question and its answer
os.environ.update(VORQIFY_PARTS="3", VORQIFY_COPIES="1", VORQIFY_PLACES="2",
                  VORQIFY_CONTEXT=str(CONTEXT))
if os.environ.get("VORQIFY_GPU") != "1":
    os.environ["VORQIFY_THREADS"] = str(max(1, (os.cpu_count() or 2) // 2))

import cluster  # noqa: E402  (the settings above must come first)
from stand_in_server import StandInServer  # noqa: E402

PORT = 9200      # MODEL_URL in vorqify-server
# vorqify-server runs in Docker, and can't reach programs that listen only on 127.0.0.1
ADDRESS = os.environ.get("VORQIFY_ADDRESS") or "127.0.0.1"


def say(text):
    print(f"[{time.strftime('%H:%M:%S')}] {text}", flush=True)


def main(model, name):
    cluster.plan(model, quiet=True)
    cluster.up(copies=1, delay_ms=0)
    StandInServer(PORT, [(cluster.FIRST_PORT, cluster.STATUS_BASE)],
                  dict(id=cluster.MODEL_ID, name=name, context_window_tokens=CONTEXT), ADDRESS)
    say(f"Ready. {name} answers questions from vorqify-server, in 3 parts through 3 routers.")
    say("Keep this window open. Ctrl+C stops the model.")
    while True:
        time.sleep(2)
        cluster.check_running()


if __name__ == "__main__":
    if len(sys.argv) != 3 or not cluster.AGENT:
        sys.exit("Start start.sh instead.")
    # a closed terminal must also stop the engines
    for number in (signal.SIGTERM, signal.SIGHUP):
        signal.signal(number, lambda *_: sys.exit(0))
    try:
        main(*sys.argv[1:])
    except KeyboardInterrupt:
        say("Stopped")
    except (RuntimeError, OSError) as error:
        sys.exit(f"\n{error}")
    finally:
        cluster.down()
