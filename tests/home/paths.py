"""Which computers answered each question in the last home test, from the router's log.

    python3 tests/home/paths.py
"""
import json
import time
from pathlib import Path

EVENTS = Path(__file__).resolve().parents[2] / "prototype" / "run" / "events.jsonl"
NAMES = {"1": "Ubuntu", "11": "MacBook", "12": "Ubuntu (spare)", "21": "Ubuntu"}

events = [json.loads(line) for line in open(EVENTS)]
questions = {}
for event in events:
    if event["at"] != "1" or "question" not in event:   # the first part leads
        continue
    if event["event"] == "path":
        questions[event["question"]] = dict(start=event["time"], path=event["path"], note="")
    question = questions.get(event["question"])
    if question and event["event"] == "replaced":
        question["note"] = f", then {NAMES.get(event['member'], event['member'])} for part 2"
    elif question and event["event"] == "ended":
        question["seconds"] = event["time"] - question["start"]

for question in questions.values():
    start = time.strftime("%H:%M:%S", time.localtime(question["start"]))
    took = f"{question['seconds']:5.1f} s" if "seconds" in question else "not ended"
    print(f"{start}  {took}  {' > '.join(NAMES.get(m, m) for m in question['path'])}"
          f"{question['note']}")
