# vorqify-app architecture

Status: early design, 26 December 2026. There is no usable release yet.

- **Measured** means we tested it ourselves.
- **Estimate** means we calculated it and have not tested it.
- Everything else is a plan that can change.

## 1. What this app does

vorqify-app lets people share their GPU, so that many computers together can run an AI model that is too big for one of them. The first models are for coding, and text only.

The app:

- checks the computer's GPU, disk and connection;
- downloads and runs one part of a model;
- passes results to the computers that hold the next parts;
- keeps answers going when a computer leaves;
- stops when the owner needs the GPU.

**It uses the GPU only.** It does not load model parts into normal memory, because people use their computers at the same time.

## 2. How a big model is split

A model is a stack of layers that must run in order. Each computer holds some of the layers.

```
  Question
     |
     v
  [Part 1] --> [Part 2] --> [Part 3] --> next words
     ^                                       |
     +---------------------------------------+
            repeated for each step
```

Our first big test model is Qwen3-Coder-Next (80B). It has 48 layers of about 1 GB each at 4-bit.

| Model | GPU memory | Parts in one path | Computers for 3 copies |
|---|---|---|---|
| 80B | 8 GB | 8 | 24 |
| 80B | 12 GB | 5 | 15 |
| 80B | 24 GB | 3 | 9 |
| 200B | 8 GB | 20 | 60 |
| 200B | 24 GB | 6 | 18 |

*Estimates, with about 2 GB kept free on each card for conversations.*

## 3. Components

| Component | Job |
|---|---|
| **Engine** | Runs a group of layers. We use Skippy, the engine from [Mesh LLM](https://github.com/Mesh-LLM/mesh-llm), without changes |
| **Router** | Chooses a path for each question and recovers when a computer leaves. This is our main work |
| **Checker** | Tests the GPU, free memory, disk, upload speed and delay |
| **Downloader** | Gets only the layers this computer needs, and checks each file's fingerprint |
| **Owner controls** | Hours, power limit, data limit, pause and stop |

The app talks to the engine through one small interface, so another engine can be added later. Joining and sign-in are handled by a separate service, which also tells the app which part to hold and which computers are in its group.

The app will be written in **Rust**, like Mesh LLM.

## 4. The router

Each part is held by several computers. Every question gets its own path:

```
 Part 1      Part 2      Part 3
 [ A ]       [ D*]       [ G ]
 [ B*]  -->  [ E ]  -->  [ H*]
 [ C ]       [ F ]       [ I ]

 * = the path chosen for this question
```

### Choosing a path

1. Each app measures the delay to other computers in its group.
2. The router adds up the delay, the GPU speed and how busy each computer is.
3. It picks the fastest path. The question stays on it, because each computer remembers its part of the conversation.

### When a computer leaves

1. The sender keeps a copy of what it sent to the next part.
2. The router notices the loss. A closed connection is seen at once. A frozen computer is found by a check every half second, with a limit of one second.
3. The router picks another copy of the missing part only.
4. It sends the saved data again. The new computer rebuilds its part of the conversation.
5. Output that was already sent is dropped, and the answer continues.

### What we learned from Petals

[Petals](https://github.com/bigscience-workshop/petals) (MIT license) solved much of this earlier. We read its code but did not run it.

| Topic | Petals | Our plan |
|---|---|---|
| Path search | Shortest path by delay and speed | The same idea, plus how busy each computer is |
| Recovery | Replaces only the lost part | The same idea |
| Many questions at once | Each GPU handles them one after another | Combine them into one batch |
| Data between parts | Also returns to the asking computer after every part | Goes directly to the next computer |
| A frozen computer | Waits up to 3 minutes | Found within a few seconds |

## 5. Other ways to stay fast

- **Several words per trip:** a small draft model guesses the next words, and the big model checks them together. This model type keeps a running memory that cannot simply step back, so each computer must save checkpoints.
- **Nearby groups:** paths use computers with low delay between them.
- **Many questions at once:** with one question, only one computer in the path works at a time. With many, all of them can work together.
- **Whole models first:** if a model fits on one GPU, we do not split it.

| Parts in a path | 30 ms per trip | 10 ms per trip | 10 ms, two words kept per trip |
|---|---|---|---|
| 3 | 11 | 33 | 67 |
| 8 | 4 | 12 | 25 |
| 20 | 2 | 5 | 10 |

*Best possible tokens a second for one answer, before GPU time. A token is a piece of a word. Estimates. Our test came out 10 to 25% lower for one word per trip.*

## 6. Internet use

For the 80B model, each token sends about 8 KB from one computer to the next, or 4 KB when compressed.

| Work | Data per computer | Time at 20 Mbit/s upload |
|---|---|---|
| Reading an input of 10,000 tokens | about 80 MB | about 33 seconds |
| The same, compressed to half | about 40 MB | about 16 seconds |

*Estimates.* Long inputs are common in coding, so we need compression and reuse of text that was already read.

## 7. Test results so far

The first two tests used a tiny model (SmolLM2 135M) on one computer **without GPUs**, with a simulated delay of 30 ms per trip. The engine was Skippy 0.80.0. The numbers in this section are **measured**, unless marked as an estimate.

### Splitting, one copy of each part

| Parts | One question | 48 questions at once, total |
|---|---|---|
| 3 | 8.5 tokens a second | about 195 |
| 5 | 5.6 | about 167 |
| 8 | 3.7 | about 133 |

When one part stopped, all 12 running answers failed.

### Three copies of each part

We used 8 parts with 3 copies each and a small test router, then switched copies off during answers.

- Answers continued. The text was word for word the same after losing any part except the first.
- Each question took its own path, with **no change to the engine** and no loss of speed.
- It survived two neighbours lost together, and three parts lost one after another.
- With six questions running, only the two using the lost copy paused.
- With all copies of a part gone, the answer waited and finished after one came back.

Longest pause, with the links set to feel like the 80B model on a 20 Mbit/s upload:

| Conversation so far | App closed | Computer frozen | First part lost |
|---|---|---|---|
| About 25 tokens | 0.5 s | 1.5 s | 1.7 s |
| About 430 tokens | 1.4 s | 2.5 s | 8.7 s |
| About 1,560 tokens | 4.6 s | 5.8 s | 12.9 s |

We repeated the three-copy tests with the tidied router in [prototype/](../prototype/README.md). Every answer finished, and the pauses were about the same, from 0.1 seconds longer to 1.3 seconds shorter. The wording changed in 2 of 4 tries after losing the first part, as before.

### The 80B on three real GPUs

Three rented RTX 3090 class cards, each in a different country, ran Qwen3-Coder-Next with unmodified Mesh LLM 0.81.0. Round trips were 45 to 73 ms. There were no copies and no router.

| | Measured |
|---|---|
| One question | 9.6 to 11.9 tokens a second |
| Six questions at once, total | 31 to 33, about 3.0 to 3.3 times more |
| First word after an 8,000-token input | 3.3 s |
| GPUs busy with six questions | about 10% |

The network wait sets the speed, not the GPUs. More than six questions at once never loaded, so that is still open. These machines had much faster connections than most homes. Details, limits and scripts are in [prototype/gpu-test/](../prototype/gpu-test/README.md).

### Known weak spots

1. **Long conversations pause longer.** We estimate 13 seconds or more at 8,000 tokens. A second computer that follows along from the start could avoid most of the wait, but doubles the work for that part.
2. **The first part is special.** It holds the connection to the user. Losing it means reading the whole conversation again, and in 2 of 4 tries the wording changed. It should run on the user's own computer or a reliable one.
3. **The test router was one central program** that kept the saved data in normal memory. The real one should run on the members' computers, and keep that data on disk or in GPU memory.

### Not tested yet

Any real home connection or router, more than six questions at once on the 80B, and losing a computer while real GPUs are answering.

## 8. Next validation steps

| Step | What | Pass |
|---|---|---|
| 1 (done) | Move the test router into this project and tidy it | The tests with three copies in section 7 pass from here |
| 2 (done, both goals met) | 80B split over 3 GPUs in different cities | 7 tokens a second for one question, and 3 times more in total with many |
| 3 | The same with 6 GPUs, two copies of each part | Answers continue after losing any part except the first, with a pause under 10 seconds at 1,500 tokens |

The test router is written in Python. It is a throwaway prototype and will be rewritten in Rust.

## 9. Privacy and safety

**Do not send secret code or private data through a split model.** The computers that run the parts process your text. Encrypted connections do not prevent this. [One study](https://arxiv.org/html/2503.09022v3) recovered up to 88% of a question from a split model.

| Danger | Plan |
|---|---|
| Generated code harms a computer | The app never runs code that the model writes |
| Someone changes the app or a model file | Signed updates, and a fingerprint check on every file |
| Attack from the network | Encrypted connections, approved computers only, and few permissions |

**Never put passwords, keys or other people's conversations in this project,** including in logs and test files.

## 10. Suggested folders

```
vorqify-app/
  README.md          what it is and how to start
  LICENSE            Apache 2.0
  docs/
    ARCHITECTURE.md  this document
  router/            path choice and recovery (Rust)
  engine/            the small interface to Skippy
  app/               checks, downloads and owner controls
  tests/             splitting and recovery tests
  prototype/         the Python test router, until it is replaced
```

## 11. Projects we learn from

| Project | Useful for | License |
|---|---|---|
| [Mesh LLM](https://github.com/Mesh-LLM/mesh-llm) | Engine and connections | Apache 2.0 |
| [Petals](https://github.com/bigscience-workshop/petals) | Copies, paths and recovery | MIT |
| [Shard](https://github.com/leyten/shard) | Several words per trip | Apache 2.0 |
| [Parallax](https://arxiv.org/abs/2509.26182) | Placing parts and choosing paths | Apache 2.0 |

If we copy code from any of them, we keep its license notice.
