"""The owner comes first: when an agent shares, and how fast it stops.

    python3 owner_test.py MODEL.gguf

A stand-in desktop says how long nobody has used the computer, and a made-up card says
which programs use it. "A few minutes" are 5 seconds here. Needs the same as
join_test.py, and the program dbus-daemon.
"""
import json
import shutil
import subprocess
import sys
import time
from pathlib import Path

import join_test  # it comes first, because it also chooses the settings
from join_test import FOLDER, WEB, agents, engines, made_up_card, share, status, web
import cluster
import failure_tests
from failure_tests import Question, Report

IDLE_AFTER = 5
TOKENS = 200


def main(report, model):
    def check(what, good, detail=""):
        print("ok  " if good else "FAIL", what, detail, flush=True)
        report.failed |= not good

    def wait_for(state, pause=None):
        start = time.monotonic()
        cluster.wait_until(lambda: status("a")["state"] == state
                           and status("a").get("pause") == pause, f"{state} {pause}", 90)
        return time.monotonic() - start

    def stops(what, pause):
        """The engine must be gone soon after `what` has happened."""
        start = time.monotonic()
        cluster.wait_until(lambda: not engines("a"), what, 30)
        took = time.monotonic() - start
        wait_for("paused", pause)
        check(what, took < limits.get(pause, 2), f"the engine is gone after {took:.1f} s")

    limits = {"card_in_use": 5, "hot": 13}   # a short peak must not count
    shutil.rmtree(FOLDER, ignore_errors=True)
    cluster.plan(model, quiet=True)
    join_test.publish(model, model)
    cluster.member_server_options += ["--model", str(WEB / "model.json"), web("model.json"),
                                      "--speed-test", str(WEB / "speed.json"), web("speed.json")]
    failure_tests.start(delay_ms=10)
    reference = Question(0, TOKENS).finish()
    # Without the only copy of the second part, the agent gets it and has to do the work.
    everybody = json.loads(cluster.GROUP.read_text())["members"]
    cluster.set_members([m for m in everybody if m["id"] != cluster.member(1, 0)])

    env = made_up_card("a", 8000)
    programs = FOLDER / "a" / "driver" / "programs"
    idle = FOLDER / "idle"
    desktop = Path(cluster.AGENT).parent / "examples" / "stand_in_desktop"
    bus = subprocess.Popen(["dbus-daemon", "--session", "--nofork", "--print-address"],
                           stdout=subprocess.PIPE, text=True)
    agents["bus"] = bus
    env["DBUS_SESSION_BUS_ADDRESS"] = bus.stdout.readline().strip()
    options = ["--idle-after", str(IDLE_AFTER)]

    def touch_mouse():
        idle.write_text("0")

    def go_away():
        idle.write_text(str(IDLE_AFTER * 1000))

    share("a", *options, card=True, env=env)
    wait_for("paused", "unknown")
    check("without a known desktop it does not share", not engines("a"))
    touch_mouse()
    agents["desktop"] = subprocess.Popen([desktop, idle], env=env)
    wait_for("paused", "in_use")
    state = status("a")
    check("it has its files, and waits until the owner leaves", state["mode"] == "idle"
          and state["model"] is not None and state["computer"]["speed"] is not None)

    go_away()
    took = wait_for("ready")
    check("it shares when nobody uses the computer", True, f"after {took:.1f} s")
    question = Question(0, TOKENS)
    question.wait_for(20)
    check("it answers for the group", status("a")["questions"] == 1)
    cluster.set_members(everybody)
    cluster.wait_until(lambda: status("a")["connected"] == 3, "the other copy")
    touch_mouse()
    stops("the owner comes back", "in_use")
    question.finish()
    report.check("another copy finishes the answer", question, reference)

    tell("always")
    took = wait_for("ready")
    check("Always: it shares while the owner works", True, f"after {took:.1f} s")
    clock = programs.parent / "clock"
    # as on a real GTX 1660 Ti with nothing but the desktop
    clock.write_text("435")
    programs.write_text("    0    1    G    35    2    Xorg\n    0    2    G    30    2    firefox\n")
    time.sleep(5)
    check("it shares next to a normal desktop", status("a")["state"] == "ready")
    clock.write_text("1800")
    programs.write_text("    0    1    G    60    10    game\n")
    stops("a game starts", "card_in_use")
    programs.write_text("    0    1    G    3    10    game\n")
    took = wait_for("ready")
    check("it goes on after the game", took > IDLE_AFTER - 1.5, f"after {took:.1f} s")
    programs.write_text("    0    3    C    97    40    python3\n")
    stops("another AI program starts", "card_in_use")
    programs.write_text("")
    wait_for("ready")
    heat = programs.parent / "heat"
    heat.write_text("86")
    stops("the card is too hot", "hot")
    heat.write_text("80")
    time.sleep(3)
    check("a little cooler is not enough", status("a")["pause"] == "hot")
    heat.write_text("69")
    took = wait_for("ready")
    check("it goes on when the card has cooled down", True, f"after {took:.1f} s")
    tell("pause")
    stops("Pause", "asked")
    tell("resume")
    wait_for("ready")
    check("and it goes on", True)

    tell("stop")
    agents["a"].wait(5)
    share("a", *options, card=True, env=env)
    wait_for("ready")
    check("the choice is remembered", status("a")["mode"] == "always")
    tell("idle")
    stops("back to Idle, while the owner works", "in_use")
    (programs.parent / "broken").touch()   # the engine quietly takes the processor
    tell("always")
    cluster.wait_until(lambda: status("a")["state"] == "problem", "a problem", 90)
    check("it says so if the engine does not use the card",
          "graphics card" in status("a")["message"])


def tell(command):
    subprocess.run([cluster.AGENT, command, "--data", FOLDER / "a"], check=True)


if __name__ == "__main__":
    if len(sys.argv) != 2 or not cluster.AGENT:
        sys.exit(__doc__)
    result = Report()
    try:
        main(result, Path(sys.argv[1]).resolve())
    finally:
        for process in agents.values():
            if process.poll() is None:
                process.terminate()
                process.wait(10)
        cluster.down()
    sys.exit(result.failed)
