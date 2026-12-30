"""Puts the answers from the log of practice_server.py together again.

    python3 rent.py practice logs server 4000 | python3 practice_answers.py FOLDER

Writes FOLDER/thinking-NUMBER.jsonl, for `practice/practice.ts test` in vorqify-server.
"""
import base64
import collections
import json
import lzma
import sys
from pathlib import Path

pieces = collections.defaultdict(dict)
for line in sys.stdin:
    words = line.split()
    if words[:1] == ["VQ"] and words[2:4] == ["server", "answer"] and len(words) == 8:
        number, count = map(int, words[6].split("/"))
        pieces[words[4], words[5], count][number] = words[7]
answers = collections.defaultdict(list)
for (most, name, count), found in pieces.items():
    if len(found) < count:
        print(f"{name} with {most}: only {len(found)} of {count} pieces")
        continue
    answers[most].append(lzma.decompress(base64.b64decode("".join(found[n] for n in range(1, count + 1)))).decode())
for most, rows in answers.items():
    Path(sys.argv[1], f"thinking-{most}.jsonl").write_text("".join(json.dumps(json.loads(row)) + "\n" for row in rows))
    print(f"{len(rows)} answers with {most} tokens of thoughts")
