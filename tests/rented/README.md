# The test with 6 rented cards

It answers three questions with our own programs, and not with Mesh LLM's:

- Do they work between real cards in different countries?
- What happens when a computer leaves during an answer?
- How many people can ask at the same time?

**This costs real money, and needs yucelz's yes to the price each time.** The rehearsal is free.

## How it works

| Machine | What it does |
|---|---|
| 1 small one | Builds our programs, runs vorqify-server and `server.py`, asks the questions, and measures |
| 6 cards | Run the real sharing program. `card.py` starts and stops it, as `server.py` says |

The 80B is split into 3 parts, with 2 copies of each. The cards download their parts from Hugging Face. Nobody has to steer the test: results are lines with `VQ result` in the log of the small machine, and in the end the cards are sent away.

The machines recognise our server by a throwaway certificate, so it needs no domain. All accounts and questions are made up, because the owners of rented machines could read them. They could also read our code, so the documents of vorqify-server stay out of the package.

## The limit

`rent.py` adds up the most that all machines can cost until they delete themselves, with everything already spent, and refuses above **$7**. Every machine starts a timer before anything else, and deletes itself after 2 hours (the small one after 2.25), even if nobody is watching. `rent.py watch` also deletes machines that never start. Keep automatic top-up off.

## The free rehearsal

On one Linux computer, with a small model on the processor. It needs nginx, PostgreSQL's programs, and vorqify-server next to vorqify-app.

1. Build: `cargo build --release -p vorqify-agent`, then `cargo build --release -p vorqify-model --example prepare_model`, and `cargo build --release` in vorqify-server.
2. Put [the engine](https://github.com/Mesh-LLM/skippy/releases/tag/v0.80.18) for the processor into a folder, packed, and unpack a copy.
3. Describe a small model. The address must be the one of the same file, with a fixed version:

       export SKIPPY=.../skippy ENGINES=/folder/with/packed/engines KINDS=cpu
       bash describe.sh small.gguf https://huggingface.co/.../small.gguf "Small model" 3 4096 300 small 2 4

4. Add `127.0.0.1 vorqify.test` to `/etc/hosts`, and run `python3 rehearse.py small`. It takes about 10 minutes.

## The real test

1. Describe the 80B, once. It needs the whole file (48.5 GB) and the engine `cuda12`:

       KINDS=cuda12 bash describe.sh 80b.gguf https://huggingface.co/.../80b.gguf "Qwen3 Coder Next 80B" 3 16384 3000 80b 6 12

2. `python3 rent.py offers` shows today's price. **Ask yucelz.**
3. `python3 rent.py server 80b`, and wait until `python3 rent.py logs server` says *ready for the cards*.
4. Keep `python3 rent.py watch` running from now on.
5. `python3 rent.py cards 1`. Go on only when `logs card-1` says *ready*. If something is wrong, it has cost only cents.
6. `python3 rent.py cards 5`, and read the results with `python3 rent.py logs server 200`.
7. **`python3 rent.py delete all`, and then `python3 rent.py list` must say 0 machines.**

The first model is a tiny one, `model-2.json`, signed with the same key. It shows in minutes whether the cards reach each other directly. New code goes to running machines with `rent.py update 80b`, and the cards get the new program at their next start.

It was done on 28 December 2026 for $3.08. Results: [ARCHITECTURE.md](../../docs/ARCHITECTURE.md), section 14.

## What it does not show

Home internet, which is slower than these lines. Windows. Cards with less than 24 GB.
