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

## The short test of our own relay

Computers at home find a direct way to each other only with a relay of our own (row D4). This test needs less than an hour, with a tiny model, one small machine and 4 cheap cards in 4 countries. The cards have no open ports, so they are behind a router like a computer at home. It measures:

- Which cards reach each other directly, and how fast an answer is.
- What happens when the relay ends during an answer.
- The same when the relay's UDP port is closed. Then all data takes the relay's HTTPS port, as in a network that blocks UDP.

The relay does not use the usual ports 443 and 7842, because Vast.ai gives random ones.

**Rehearsal, free:** `homes.py` makes 6 homes on one Linux computer, each behind its own router. Four are usual ones, one is strict, and one blocks UDP. It needs root, iproute2, iptables, and `iroh-relay` 1.7.0 (`cargo install iroh-relay --version 1.7.0 --features server --locked`).

    python3 rehearse.py small 2 relay

If this computer cannot reach the download server, put the model and the packed engine into `small/files`, and describe them with the address `https://vorqify.test:8443/rehearsal/files`.

**The real test:** the same commands as above, with the word `relay`: `python3 rent.py relay offers`, then `relay server FOLDER`, `relay watch`, `relay cards 4`, `relay logs server` and `relay delete all`. FOLDER needs `model-2.json` of a tiny model. The limit is **$1.50**, and every machine deletes itself after at most 1.25 hours. It needs yucelz's yes to the price, too.

**Done on 28 December 2026 for $0.26.** Everything went through our relay, and nothing directly. The likely reason is that rented cards are in containers on plain servers, and these are not like a home router: with `VQ_LIKE_SERVERS=1` the same happens in the rehearsal. So this test shows what the relay can do, but not what computers at home can do. Results: [ARCHITECTURE.md](../../docs/ARCHITECTURE.md), section 14.

## The test of a model that thinks

For Muse Glimmer 1.5 30B, Meta's own 4-bit file, in 3 parts on 3 cards that people have at home, such as the RTX 3060 with 12 GB, in 3 countries. There is one copy of each part, so this test does not show what happens when a card leaves. It measures:

- How fast an answer is, for one question and for 4 at once, and how long 8,000 tokens take to read.
- How long the model thinks before the first word, with a limit of 2,000 tokens, and how long an answer takes without thoughts.
- How many of the 6 projects in `broken/` the small agent repairs without thoughts, and with a limit of 2,000 and 4,000 tokens. `repairs.ts` runs the same steps as the extension, and accepts every change. Each project has 2 or 3 mistakes, some of them in different files. They are not from our exam.

The commands are the same with the word `muse`. FOLDER needs both descriptions, signed with the same key:

    KINDS=cuda12 bash describe.sh tiny.gguf https://huggingface.co/.../tiny.gguf "Tiny" 3 4096 700 muse 2
    KINDS=cuda12 bash describe.sh muse.gguf https://huggingface.co/.../muse.gguf "Muse Glimmer 1.5 30B" 3 32768 3500 muse 4
    python3 rent.py muse offers

Then `muse server FOLDER`, `muse watch`, `muse cards 1`, `muse cards 2`, `muse logs server 200` and `muse delete all`. It takes about 2 hours. The limit is **$2**, and it needs yucelz's yes to the price, too.

**Done on 28 December 2026 for $0.85.** Results: [ARCHITECTURE.md](../../docs/ARCHITECTURE.md), section 14.

**Rehearsal, free:** `VQ_TRY=2 VQ_THINKING=0,25 VQ_TOKENS=20 VQ_LONG_INPUT=500 VQ_MINUTES=14 python3 rehearse.py small 4 muse`, where model 4 is a Muse that was cut to 6 layers. Its answers make no sense, but every step runs.

## The test of the practice repairs

One RTX 3090 holds all of Muse in two parts, side by side, and tries every practice task of vorqify-server twice: without thoughts, and with a limit of 2,000 tokens. The rented machines run no tests. The answers go into the log, and are tested on our side.

FOLDER needs `model-6.json` in 2 parts, `maker.pub`, and `practice.json`, the list of tasks as `practice/practice.ts send` gives them to the server.

    KINDS=cuda12 bash describe.sh muse.gguf https://huggingface.co/.../muse.gguf "Muse Glimmer 1.5 30B" 2 12288 2800 FOLDER 6
    python3 rent.py practice offers

Then `practice server FOLDER`, `practice watch`, `practice cards 1`, `practice logs server 4000 | python3 practice_answers.py FOLDER` and `practice delete all`. In vorqify-server, `node practice/practice.ts test FOLDER/thinking-0.jsonl` runs the tests. The limit is **$1.50**, and it needs yucelz's yes to the price, too.

**Rehearsal, free:** `VQ_THINKING=0,2000 python3 rehearse.py small 2 practice`, with a model in 2 parts.

## What it does not show

Home internet, which is slower than these lines. Windows. Cards with less than 24 GB.
