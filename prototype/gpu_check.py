"""Run a small split model on this computer's GPU, and lose parts while it answers.

    python3 gpu_check.py /path/to/model.gguf

The model is cut into 3 parts with 2 copies of each, so six engines share one GPU.
It checks speed, recovery, and how fast the GPU memory is free after stopping.
It takes about 5 minutes and exits with 1 on a failure. Close games first.
"""
import os
import signal
import subprocess
import sys
import time

os.environ.setdefault("VORQIFY_PARTS", "3")
os.environ.setdefault("VORQIFY_COPIES", "2")
os.environ.setdefault("VORQIFY_GPU", "1")
# every engine reserves room for six full conversations, so short ones save a lot:
# 2048 tokens need 2.7 GB for this alone and did not fit on a 6 GB card, 512 need 0.7 GB
os.environ.setdefault("VORQIFY_CONTEXT", "512")

import cluster  # noqa: E402  (the settings above must come first)
from failure_tests import Question, Report, current_path, restore  # noqa: E402

TOKENS = 100
LAST = cluster.PARTS - 1


def say(text):
    print(f"[{time.strftime('%H:%M:%S')}] {text}", flush=True)


def gpu(field):
    """One number from nvidia-smi, or None without an NVIDIA card."""
    try:
        output = subprocess.run(
            ["nvidia-smi", f"--query-gpu={field}", "--format=csv,noheader,nounits"],
            capture_output=True, text=True, check=True).stdout
        return int(output.splitlines()[0])
    except (OSError, subprocess.CalledProcessError, ValueError, IndexError):
        return None


def speed(questions):
    """Total tokens a second, from the first word to the last."""
    questions = [q for q in questions if len(q.times) > 1]
    if not questions:
        return 0
    start = min(q.times[0] for q in questions)
    end = max(q.times[-1] for q in questions)
    return sum(len(q.times) for q in questions) / (end - start)


def ask(count):
    questions = [Question(i, TOKENS, first=i % cluster.COPIES) for i in range(count)]
    busy = []
    while any(q.is_alive() for q in questions):
        busy.append(gpu("utilization.gpu"))
        time.sleep(0.25)
    for question in questions:
        question.finish()
    busy = [b for b in busy if b is not None]
    return questions, max(busy, default=None)


def measure_speed(report, delay_ms):
    print()
    say(f"{delay_ms} ms for each trip: loading six engines")
    cluster.up(delay_ms=delay_ms)
    say(f"loaded, the card uses {gpu('memory.used')} MiB. Warming up")
    ask(1)   # the first question also warms up the GPU
    for count in (1, 6):
        questions, busy = ask(count)
        for question in questions:
            report.check(f"{count} at once", question)
        print(f"     total {speed(questions):.1f} tokens a second, GPU at most {busy}% busy")


def lose_parts(report):
    print()
    say("closing parts during answers")
    time.sleep(16)   # the router starts its health checks after 15 seconds
    reference = Question(0, TOKENS).finish()
    report.check("no failure", reference)
    for name, part in (("middle part closed", 1), ("last part closed", LAST),
                       ("first part closed", 0)):
        question = Question(0, TOKENS)
        question.wait_for(30)
        lost = (part, current_path()[part])
        cluster.kill(*lost)
        question.finish()
        report.check(name, question, reference, same_text_required=part != 0)
        restore([lost])


def free_memory(before):
    used = gpu("memory.used")
    started = time.monotonic()
    cluster.down()
    if used is None:
        return
    while gpu("memory.used") > before + 50 and time.monotonic() < started + 30:
        time.sleep(0.05)
    print(f"\nGPU memory: {before} MiB before, {used} MiB with six engines, "
          f"{gpu('memory.used')} MiB {time.monotonic() - started:.1f} s after stopping")


def main():
    if len(sys.argv) != 2 or not os.path.isfile(sys.argv[1]):
        sys.exit(__doc__)
    before = gpu("memory.used")
    if before is None:
        print("No NVIDIA card found, so this run cannot show anything about a GPU.")
    report = Report()
    # a closed terminal must also stop the engines
    for number in (signal.SIGTERM, signal.SIGHUP):
        signal.signal(number, lambda *_: sys.exit(1))
    try:
        say("splitting the model into parts")
        cluster.plan(sys.argv[1], quiet=True)
        measure_speed(report, delay_ms=0)
        measure_speed(report, delay_ms=30)
        lose_parts(report)
        free_memory(before)
    except RuntimeError as error:
        report.failed = True
        print(f"\n{error}\n\nThe card uses {gpu('memory.used')} "
              f"of {gpu('memory.total')} MiB")
    finally:
        cluster.down()
    print("\nFAILED. The reasons are in run/part-*.log and run/router.log"
          if report.failed else "\nAll good")
    sys.exit(report.failed)


if __name__ == "__main__":
    main()
