# 80B test on three rented GPUs

On 27 December 2026 we ran Qwen3-Coder-Next (80B, Q4_K_M, 48.4 GB) split over three rented RTX 3090 or 3090 Ti cards, each in a different country. This used unmodified [Mesh LLM](https://github.com/Mesh-LLM/mesh-llm) 0.81.0. The [test router](../README.md) was not part of it.

## Results

| | Round 1 | Round 2, first setting | Round 2, second setting |
|---|---|---|---|
| Countries | Poland, Bulgaria, Greece | Czechia, Bulgaria, Greece | Czechia, Bulgaria, Greece |
| Longest conversation set | 8,000 tokens (see note) | 8,000 tokens (see note) | 16,000 tokens |
| **One question** | **9.6 to 9.7 tokens a second** | **11.9** | **11.2** |
| **Six at once, total** | **30.8** | **33.4** | **31.5** |
| Six at once, each | 5.7 | 5.8 | 6.0 |
| More work than one question | 3.3 times | 3.0 times | 3.1 times |
| GPUs busy, one question | about 2% | about 4% | about 2% |
| GPUs busy, six at once | about 9% | about 11% | about 10% |

Each answer was 200 tokens. The speed of one question is measured after its first word. "More work" compares total tokens a second, including the wait for the first word.

In round 1 we also asked 12 questions at once. Only six run together, so the total stayed at 28 and the others waited.

**Long inputs, one question, second setting of round 2:**

| Input | First word after |
|---|---|
| 4,047 tokens | 2.2 s |
| 8,047 tokens | 3.3 s |
| 13,047 tokens | 3.9 s |

The goals were 7 tokens a second for one question and 3 times more in total with many. **Both were met, the second one only just.**

## What we learned

1. **The GPUs mostly wait.** They were busy about a tenth of the time with six questions. The wait for the network sets the speed, so more questions at once, or several words per trip, should help most.
2. **The leader's settings count.** Mesh LLM picks which machine leads the split, and that machine's context size is used, not the one on the machine you ask. Give every machine the same settings.
3. **Restart every machine to change a setting.** Restarting only one left old routes behind, and questions then failed.
4. **Connections were direct** after starting through a relay, with 45 to 73 ms round trips.
5. Loading took about 3 minutes once every machine had the files. Every machine needs the full 48.4 GB file, because no ready-made split package exists for this model.

*Note:* we set 32,000 tokens on the machine that asks, but the other two were set to 8,000. An input that Mesh LLM counted as about 9,400 tokens was refused, and in round 2 its log showed another machine leading. So we believe 8,000 applied. The "throughput" strategy in round 1 made no difference, but for the same reason it may not have been used.

## What this does not show

- **Home connections.** These machines had fast lines, about 500 Mbit/s or more. Long inputs will be much slower on a 20 Mbit/s upload.
- **More than six at once.** Three settings never loaded: 32,000 tokens x 6, 8,000 x 16, and 8,000 x 12. We waited 5 to 8 minutes each time. GPU memory is a likely reason for the first two, but we did not confirm it, and it does not explain the third.
- **Losing a machine.** That is the next step, with six GPUs.
- **Answer quality,** or the speed of the same model on one big GPU.
- These are single runs, so small differences between columns mean little.

## Cost

$2.77 for everything, including the failed settings and about 8 cents of trial runs. Three machines cost about $0.75 an hour.

## Files

| File | What it does |
|---|---|
| `control.py` | Rents, steers and deletes the machines through the Vast.ai API |
| `node.py` | Runs on each machine: connects, loads, asks and measures |
| `pget.py` | Downloads one big file in many pieces |
| `rehearse.sh` | Runs the same steps for free on one Linux computer, with a tiny model |

## Safety

- Connections are encrypted, and only machines with our throwaway owner key are let in. In a free rehearsal, a fourth machine without the key was refused.
- **The owners of rented machines can read what you send.** Use made-up questions only.
- Each machine deletes itself after the hours you set, even if `control.py` never runs again.
- `control.py` refuses more than 3 machines, more than $0.30 an hour each, or downloads above $6 per TB.
- Use a Vast.ai key without billing rights, and turn automatic top-up off.

## Run it again

**This costs real money.** Try the rehearsal first.

1. Unpack Mesh LLM 0.81.0 into `/tmp/mesh/b`, so that `/tmp/mesh/b/mesh-bundle/mesh-llm` exists. Save the tiny model from the [router guide](../README.md#2-get-the-model) as `/tmp/mesh/smol135.gguf`.
2. Make the throwaway owner key:

       mkdir -p /tmp/mesh/h/key
       HOME=/tmp/mesh/h/key /tmp/mesh/b/mesh-bundle/mesh-llm auth init --no-passphrase
       HOME=/tmp/mesh/h/key /tmp/mesh/b/mesh-bundle/mesh-llm auth status    # shows the Owner ID

3. Rehearse with `bash rehearse.sh`. It takes about 2 minutes.
4. Copy the key file `/tmp/mesh/h/key/.mesh-llm/owner-keystore.json` to `~/vq-owner-keystore.json`, and put the Owner ID in `~/vq-owner-id`.
5. Rent machine `a`, then read its join token from its log:

       export VAST_API_KEY=...
       export SKIP_TINY=1
       python3 control.py rent a Czechia 2
       python3 control.py logs ID          # wait for the line with JOIN

6. Rent `b` and `c` with that token: `python3 control.py rent b Bulgaria 2 TOKEN`.
7. When all three show `download done`, set the same label on `b` and `c`. When both show `started for`, set it on `a`:

       python3 control.py label ID 'vq-b+cfg0:16384:6:balanced:1,6:4000,8000'

   The parts are a new name each time, context size, questions that can run together, strategy, how many to ask at once, and long input sizes.
8. Read the `result` lines in the log of `a`. To try another setting, use a new name such as `cfg1`. If it never loads, `control.py reboot ID` on `a` starts it afresh.
9. **Delete all three and check that the list is empty:**

       python3 control.py delete ID ID ID
       python3 control.py list             # must say 0 machines
