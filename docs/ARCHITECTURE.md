# vorqify-app architecture

Version 1.27, 30 December 2026. New in 1.27: version 0.1 for beta testers comes without sharing (section 2). New in 1.26: members' cards first practise repairs that build our model, and an outside service answers questions at first (sections 1 and 12). New in 1.25: our relay can use any port, tested with 6 made-up homes, and equally good computers take turns (sections 5 and 14). New in 1.24: the server tells the members where our relays are, and sharing works inside a container (sections 7, 8.4 and 14). New in 1.23: the agent leaves politely, and slows down when the owner needs the internet (sections 8.4 and 14). New in 1.22: vorqify-server gives questions to members' computers and moves them when a computer leaves (sections 9 and 14). New in 1.21: on Linux the sharing program is locked away from personal files (sections 6.4 and 14). New in 1.20: *Share my GPU* works in the extension, and vorqify-server tells each computer which part to hold (sections 8.1, 8.2, 9, 12 and 14). New in 1.19: the agent has the two sharing choices and pause (sections 8.4 and 14). New in 1.18: the agent exists, and a new computer joins a group with one command (sections 8.2, 9, 10, 12 and 14). A note about bigger models with Mixture of Experts (section 13). New in 1.17: questions from VS Code go through vorqify-server, which counts them (section 12). New in 1.16: a computer downloads only its own part of a model, and we do not have to publish model files (sections 8.2, 12 and 14). New in 1.15: saved data is in encrypted files, not in memory (sections 5.5 and 14). New in 1.14: the first test version of the extension, with login and code chat (sections 8.2 and 12). New in 1.13: the server's signed list of members (sections 6.2, 9 and 14). New in 1.12: a model answered across two real computers (section 14). New in 1.11: connections between computers are encrypted, and each computer has its own key (sections 6.2, 7 and 14). New in 1.10: the router exists in Rust and passed its tests (sections 5, 12 and 14), and the Mac has an Intel processor (sections 2 and 11). New in 1.9: results of losing parts on a real GPU (section 14). New in 1.8: the engine version is chosen, and Windows checks move to step 6 (sections 4, 11, 12 and 14). New in 1.7: the extension's code is in this project, and the website gets its own project (section 12). New in 1.6: two simple sharing choices instead of a power limit and hours, a minimum for sharing, and credits only for work done (section 8.5). New in 1.5: internet addresses are never shown, members and computers have random IDs (section 6.4), and members who do not share have a free daily limit (section 8.1). New in 1.4: members register and log in on the vorqify website, with no invitations (section 8.2). New in 1.3: a plan to lock the sharing program away from personal files (section 6.4). New in 1.2, after yucelz tried the [clickable screens](../prototype/screens/README.md): the extension asks about sharing right after sign-in, the warning before coding is one line, and there is no internet limit (sections 6 and 8). New in 1.1: members install only the VS Code extension. This version is for reading and approval before any app code is written.

- **Decided** means yucelz chose it.
- **Measured** means we tested it ourselves.
- **Estimate** means we calculated it and have not tested it.
- Everything else is **proposed**. Section 13 lists the choices that need a yes.

*A token is a piece of a word. About 7 tokens a second is comfortable reading speed.*

| If you have | Read |
|---|---|
| 5 minutes | Sections 1, 2 and 13 |
| 20 minutes | Add sections 4, 5, 6, 8 and 12 |
| More | Everything |

## 1. What this app does

vorqify-app lets people share their GPU, so that many computers together can run an AI model that is too big for one of them. The first models are for coding, and text only.

The app checks the computer, downloads one part of a model, runs it, and passes results to the computers that hold the other parts. It keeps answers going when a computer leaves, and stops when the owner needs the GPU.

**Decided on 29 December 2026:** at first, members' cards do not answer questions. An outside service runs Muse 1.5 and answers, and members' cards practise repairs that build our model, checked by tests. Members' fast computers answer questions later. Questions then go to that outside company, so the privacy text and the user agreement must say so before the first members join (H3). Splitting a model over several cards stays: we need it for the practice work now, and for bigger models later.

**It uses the GPU only** (decided). It does not load model parts into normal memory, because people use their computers at the same time.

## 2. The first version

**Decided on 30 December 2026:** the release has two steps. **Version 0.1** is a beta for about 10 invited people, with the code chat and the small agent on Linux, and on a Mac if a test there goes well. It comes without the sharing program and says that sharing is coming soon. **Version 0.2** adds sharing, after a test between different homes. The rest of this section describes the version with sharing.

**Decided:** Windows is the first target. yucelz has an Ubuntu computer and a Mac for testing, but no Windows computer.

**Decided:** members install one thing, the **vorqify extension for VS Code**. The sharing program comes with it. A setting turns GPU sharing on or off, and sharing continues after VS Code is closed. There is no separate installer.

**Proposed:** we develop on Ubuntu, and release for Windows and Linux together. Nearly all the code is the same. Section 11 explains how we test Windows.

| In the first version | Later |
|---|---|
| Windows 10 and 11, and Ubuntu 24.04 or newer, 64-bit | Mac and other Linux versions as supported platforms |
| NVIDIA cards with 8 GB or more | AMD, Intel and Apple GPUs |
| One model part per computer, or a whole small model | Several parts or models on one computer |
| A new path for each question, and recovery | A second computer that follows along, so that long conversations do not pause |
| Up to 6 questions at once, with 16,000 tokens each | More at once, when tests show that it fits |
| Pause, and two choices for when to share | A separate installer, for people who do not use VS Code |
| Normal registration on the website | Invitations, or anything else made only for the first members |
| | Several words per trip, and reuse of text already read |

The Mac has an **Intel** processor, and the engine is released only for Macs with Apple processors. So it is a second computer for connection tests, not for sharing. Section 11 explains how it can join.

"Several words per trip" waits because it changes how the engine keeps its memory. The first version leaves room for it.

## 3. How a big model is split

A model is a stack of layers that must run in order. Each computer holds some of the layers.

```
  Question
     |
     v
  [Part 1] --> [Part 2] --> [Part 3] --> next word
     ^                                       |
     +---------------------------------------+
            repeated for every word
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

**Delay limits the speed of one answer,** so a path uses computers close to each other, with as few parts as possible:

| Parts in a path | 30 ms per trip | 10 ms per trip | 10 ms, two words kept per trip (later) |
|---|---|---|---|
| 3 | 11 | 33 | 67 |
| 8 | 4 | 12 | 25 |
| 20 | 2 | 5 | 10 |

*Best possible tokens a second for one answer, before GPU time. Estimates. Our first test came out 10 to 25% lower for one word per trip.*

A **group** is the set of computers that run one model together. A model that fits on one GPU is a group with one part. The same code runs both.

## 4. The parts of the app

```
  One member's computer
  +----------------------------------------------------------+
  |  VS Code extension      tray icon      command line      |
  |  (can be closed)            |          (for testing)     |
  |            \                |               /            |
  |             v               v              v             |
  |  +----------------------------------------------------+  |
  |  | AGENT, one background program in Rust              |  |
  |  |  checker    downloader    owner controls           |  |
  |  |  server link              ROUTER                   |  |
  |  +----------------------------|-----------------------+  |
  |                               | this computer only       |
  |                        +------v-------+                  |
  |                        | ENGINE       |---> GPU          |
  |                        | (Skippy)     |                  |
  |                        +--------------+                  |
  +----------------------------------------------------------+
        | encrypted                     | encrypted
        v                               v
   vorqify-server                other members' routers
```

| Component | Job |
|---|---|
| **Agent** | The background program. It starts and stops everything else |
| **Router** | Sends each question along a path and recovers when a computer leaves. This is our main work |
| **Engine** | Runs the layers on the GPU |
| **Checker** | Tests the GPU, free memory, disk, upload speed and delay |
| **Downloader** | Gets only the files this computer needs, and checks each file's fingerprint |
| **Owner controls** | Pause, and when to share |
| **Server link** | Keeps one connection to vorqify-server |
| **Tray icon** | Shows that sharing is on, with *Pause* and *Stop*. Needed because VS Code may be closed |

The **VS Code extension** is what the member sees: register or log in, ask for code, settings, and what the GPU is doing. Its code is in this project too, in `extension/`. It carries a finished copy of the agent.

### The engine

We use [Skippy](https://github.com/Mesh-LLM/skippy), the engine inside [Mesh LLM](https://github.com/Mesh-LLM/mesh-llm), without changes. We do not run the full Mesh LLM app, because it builds one fixed chain of computers. We need a new path for each question.

- The engine is a **separate process**. If it crashes, the agent restarts it. Stopping it frees the GPU memory.
- It listens only on `127.0.0.1`, so other computers cannot reach it. All outside traffic goes through the router.
- The router sits where the engine expects the next part. In our tests this needed **no change to the engine** (measured).
- **The version we use now is Skippy 0.80.18** (20 December 2026). It passed all our router tests (section 14).
- The released engine sends anonymous usage statistics to its makers unless told not to. **We always switch that off.**
- The released engine for Linux needs Ubuntu 24.04 or newer. For older versions we would have to build it ourselves.
- Everyone in a group runs **exactly the same engine version**. The router depends on the engine's internal messages, and those can change.
- The agent uses six simple commands: check, load, start, stop, health and usage. Another engine can be added behind the same commands.

### Programs and tools

| Need | Choice | Why |
|---|---|---|
| Language | Rust | Same as the engine and Mesh LLM |
| Connections between members | [iroh](https://docs.rs/crate/iroh/1.7.0) | Finds a direct route between homes, encrypts, and identifies computers by key. Mesh LLM uses it too |
| Tray icon | A small Rust library | VS Code already gives us the window, so we do not build one |
| Local records | SQLite | One file, nothing to install |

The agent runs as a normal program of the logged-in user, **not as administrator**.

## 5. The router

Each part is held by several computers. Every question gets its own path:

```
 Part 1      Part 2      Part 3
 [ A ]       [ D*]       [ G ]
 [ B*]  -->  [ E ]  -->  [ H*]
 [ C ]       [ F ]       [ I ]

 * = the path chosen for this question
```

Our test router was one central program. **The real one has no centre.** Every member runs the same router, and each one looks after the step from itself to the next computer.

### 5.1 One question, step by step

1. vorqify-server chooses a group and sends the question to a computer that holds **part 1**. That router is the *leader* for this question.
2. The leader chooses the whole path. The routers tell each other twice a second how many questions they have, so full computers are left out. If one is full after all, it refuses, and the computer before it picks another copy. Each trip through a relay counts as 100 ms longer, so direct ways are preferred. Among paths that are at most 15% slower than the best, the choice looks random, so the work spreads.
3. Each router opens a direct connection to the next one, and the last connects back to the leader.
4. The question travels through the parts. The last part picks the next word and sends it to the leader.
5. The leader sends the word to the server, which passes it to the user. Steps 4 and 5 repeat.
6. At the end, the leader sends "stop" along the path. Everyone deletes their saved data and frees the place.

The question stays on its path until the end, because each computer remembers its part of the conversation.

### 5.2 Choosing the path

Each router measures the delay to the others in its group and shares it, with its upload speed and number of running questions, every few seconds.

```
time for one word   = every trip + every computer's waiting and working time
time to read input  = input size / slowest upload on the path
score               = time to read input + (expected words x time for one word)
```

The lowest score wins. Upload from the last part does not count, because it sends only words.

**Example** with one leader (A) and two copies of parts 2 and 3. All times are in milliseconds:

| Path | Trips | Waiting and working | One word |
|---|---|---|---|
| A, B, D | 10 + 10 + 20 | B 30, D 5 | 75 |
| A, B, E | 10 + 30 + 12 | B 30, E 5 | 87 |
| A, C, D | 25 + 15 + 20 | C 5, D 5 | 70 |
| **A, C, E** | 25 + 10 + 12 | C 5, E 5 | **57** |

B is closest to A, but it is busy, so the path through C wins.

**How it is calculated:** a shortest path search, part by part. To handle upload speed, we repeat it for each speed in the group and leave out slower computers each time. This takes very little work, even with 60 computers.

### 5.3 Keeping GPUs busy

In the 80B test the GPUs were busy only about 10% of the time, even with six questions (measured). The network wait was the limit.

- **More questions at once** is the main answer. The engine combines waiting questions into one batch.
- **Spread the load.** The waiting time in the score sends new questions to less busy computers.
- **Live questions first.** Background work fills the free places and gives way when a live question comes.
- **A full group says no.** The question waits at the server, not inside the group.

Settings with more than six at once did not load in our test, and we do not know why yet. The first version uses six.

### 5.4 When a computer leaves

Each router keeps a copy of everything it sent to the next part for this question.

```
 before:   A ----> D ----> H        D disappears

 after:    A ----> E ----> H        A sends its saved data to E
                                    E rebuilds its part
                                    H ignores what it already has
```

1. The router before the lost computer notices. A closed connection is seen at once. A frozen computer is found by a check every half second, with a limit of one second.
2. It chooses another copy of **that part only**, using the same score.
3. It sends the saved data again, and the new computer rebuilds the conversation.
4. The next computer ignores messages it already received, and the answer continues.

**Special cases**

| Case | What happens |
|---|---|
| Two neighbours leave together | The router before them replaces the first. The replacement then replaces the second |
| No copy is left | The question waits up to 60 seconds for one to return, then fails with a clear message |
| A frozen computer wakes up | Each replacement gets a higher number. Old numbers are refused, and the computer lets the question go |
| Only the engine stops, not the whole computer | Its router tells the others at once |
| A question breaks every engine that reads it | It is given up after 5 engines, so that it cannot stop a whole group |
| **Part 1 leaves** | The server gives the question and the answer so far to another part 1. This is slower, and the wording can change |
| The last part leaves | The leader keeps the words it has, and drops repeated ones |

Because part 1 is special, the server gives it to the most reliable members. If the person asking holds part 1, their own computer leads.

**Different from the test router:** it counted repeated *bytes*. The real one counts *messages*, because two different GPUs can give slightly different numbers. We still have to test recovery between different card types.

### 5.5 Saved data

| Conversation | Saved for one question | For six |
|---|---|---|
| 2,000 tokens | about 16 MB | about 100 MB |
| 16,000 tokens | about 130 MB | about 790 MB |

*Estimates for the 80B, uncompressed, for one computer.*

The router keeps it **on disk**, not in normal memory:

- Every piece of 512 bytes or more goes to a file at once. It is read again only when it is sent, one piece at a time.
- Data that arrives faster than our engine can take it waits in a file too.
- **The files are encrypted** (AES-256) with a new key at every start. The router never writes the key to a file. A changed file is noticed and not used.
- When a question ends, its files are deleted within about a second. On Linux and Mac the files have no name while they are open, so they also disappear after a crash. On Windows the next start deletes them.
- If the disk is full, the data stays in memory and the router says so.

### 5.6 What we learned from Petals

[Petals](https://github.com/bigscience-workshop/petals) (MIT license) solved much of this earlier. We read its code but did not run it.

| Topic | Petals | Our plan |
|---|---|---|
| Path search | Shortest path by delay and speed | The same idea, plus how busy each computer is |
| Recovery | Replaces only the lost part | The same idea |
| Many questions at once | Each GPU handles them one after another | Combine them into one batch |
| Data between parts | Also returns to the asking computer after every part | Goes directly to the next computer |
| A frozen computer | Waits up to 3 minutes | Found in about 1.5 seconds (measured) |

## 6. Security and privacy

### 6.1 What other members can see

**Do not send secret code or private data through a split model.** The computers that run the parts process your text, and encryption between them does not prevent this. [One study](https://arxiv.org/html/2503.09022v3) recovered up to 88% of a question from a split model.

| Who | What they could see |
|---|---|
| The member with part 1 | The full question and answer |
| The member with the last part | The answer, and possibly much of the question |
| Members in the middle | No plain text, but a skilled person could recover much of it |
| vorqify-server | The full question and answer, because it passes them on |
| Relays and internet providers | Only encrypted data, its size and its timing |

The app does not show or log questions, but a member can change their own copy of the app. So every tool that sends questions must warn the user first. In our extension this is a short text with a *Start coding* button. While an outside company answers, it says that the question and the code go to an outside company. When members' computers answer, it must say that instead.

### 6.2 How computers prove who they are

1. At the first start, the app creates a **secret key** that never leaves the computer. It is kept in the system's safe storage where there is one. Otherwise it is in a file only the owner can read.
2. The owner signs in and links the computer to their account.
3. The server sends each group a **signed list**: the public keys of its members, their parts, the model and the engine version.
4. A router accepts connections **only from keys on its list**, and only for the right step of the path.
5. A list is valid for 10 minutes and is renewed all the time. A removed member is refused as soon as the new list arrives, and after 10 minutes at the latest.

**Built so far:** points 1, 3, 4 and 5, with a stand-in for the server. The list does not name the model and the engine version yet, and the system's safe storage comes later.

- **Only the server's signature counts.** The router knows the server's public key. A changed list, a list from somebody else or an old list is ignored.
- **The router never accepts a list for longer than 10 minutes,** even if the server signs one. When a list ends and there is no new one, the router closes all connections.
- **The computer's clock must be right to about 2 minutes.** If it is not, the router says so.
- **To get the list, a computer signs its question with its own key.** Lists hold internet addresses, so the server gives them only to members of the group.
- Tests between your own computers can use a plain group file without a server. The router uses it only when it is started that way.

### 6.3 Dangers and protection

| Danger | Protection |
|---|---|
| A stranger connects | Only approved keys are accepted, and all connections are encrypted |
| Anyone can register, so a bad member can too | A new computer first gets test questions with known answers, and its work is checked more often (proposed). Accounts can be blocked |
| A member sends broken data to crash or take over an engine | The router checks the type, size and order of each message first. The engine runs with as few permissions as each system allows |
| Someone changes a model file | The fingerprint of every piece is in a signed description (section 8.2) |
| Someone changes the app | The Marketplace signs the extension, and VS Code checks it. The agent checks our own signature on the engine. Our signing key is not kept on GitHub or on the server |
| A member returns wrong results | The server sends test questions with known answers through different paths, and repeats some work on other computers |
| The model writes harmful code | **The app never runs code that a model writes** |
| The server is attacked | It can only choose from signed models and signed app versions. It cannot send commands to run |

**What remains:** a false result can go unnoticed for a while, and another program on the same computer could reach the engine. The engine is large C++ code, so a bug in it is our biggest technical risk. Our own [security check](SECURITY-CHECK.md) is done, and an outside company can follow later.

### 6.4 What sharing can reach on the member's own computer

The extension says: **"Sharing uses only your GPU. vorqify doesn't open your personal files."** A *What vorqify can see* link gives the details:

| | What |
|---|---|
| **It uses** | The card's model, driver, free memory and temperature. Free disk space, connection speed and delay. Its own folder |
| **Internet address (IP)** | Never shown. Only the computers and servers it connects to need it. Others see a random ID |
| **It does not open** | Documents, photos, projects or any other personal files |

**Internet addresses and IDs.** **Decided:** we never show an internet address (IP) publicly or on any screen. Each member and each computer gets a random ID (a UUID), and that is what screens, pages and shared logs use.

- **What we cannot hide:** two computers that work directly together must know each other's address, or they could not connect. A member with the right tools could find it there. The same is true for vorqify-server and the relay.
- **To keep this small (proposed):** the server gives addresses only to computers in the same group, never to a public lookup service. Our own logs on the member's computer show IDs, not addresses.
- Sending everything through a relay would hide the addresses, but the relay would carry all the model data and slow every answer. We do not plan this.
- The ID is separate from the computer's public key (section 6.2), which proves who it is.

This section is about sharing only. Asking for code does send the files shown next to the question.

**A promise is not enough.** The agent runs as the logged-in user, so without more protection the system would let it read that user's files. We want the system itself to block this. We may only write "vorqify **cannot** open your files" when it is true on that system.

The agent and the engine give up access to everything except their own folder, the system's program files and the GPU driver, before they connect to anyone. This is **built for Linux**:

- **The agent** can use only its own folder.
- **The engine** gets a second, smaller lock. It sees only itself, its part of the model and a folder for its temporary files, not even the secret key of the computer. It can connect only to our router on the same computer, so it cannot send anything to the internet or download anything.
- `vorqify-agent status` says in the field `locked` if the system really blocks the files. It needs Linux 5.13 for files and 6.7 for connections. Ubuntu 24.04 has 6.8.

**What stays open:** the agent itself needs the internet, and it talks to the desktop to ask if anybody uses the computer. The desktop could start other programs for it. The settings of the system in `/etc` stay readable. The engine may write to its own entry in `/proc`, because NVIDIA's library gives its threads names there and [does not start without it](https://github.com/humanfia/humanize/issues/276).

| System | How | What we know |
|---|---|---|
| **Ubuntu** | [Landlock](https://docs.kernel.org/7.0/userspace-api/landlock.html), built into Linux. A program can lock itself in, without administrator rights, and the programs it starts are locked in too | **Built, and it works without a GPU** (measured, section 14). A program that already knows a file's path can still learn that it exists and how big it is. NVIDIA's own [OpenShell](https://docs.nvidia.com/openshell/how-it-works/policies/default-policy.md) uses Landlock and opens the GPU devices, which suggests that the GPU part can work. NVIDIA's library also works inside the lock, on a GTX 1660 Ti (measured) |
| **Windows** | [AppContainer](https://learn.microsoft.com/en-us/windows/win32/secauthz/appcontainer-isolation), which limits a program to the files and connections it is given | **Unknown.** We found no NVIDIA statement that its cards work inside it, and [another project](https://github.com/super-libre/super-engine/pull/61) lists the same open question. If it fails, we keep the promise wording on Windows |
| **Mac** (later, no sharing in the first version) | [App Sandbox](https://developer.apple.com/documentation/security/protecting-user-data-with-app-sandbox.md), which blocks free access to the home folder | It is switched on when the app is signed. Whether the engine can use the graphics chip inside it is not tested |

**What this does not cover:** the extension itself runs inside VS Code and can open files, because it helps with code. That is why its code is public, it only sends the files it shows, and the sharing program is a separate process.

**Never put passwords, keys or other people's conversations in this project,** including in logs and test files.

## 7. Connections between homes

- iroh first connects through a relay, then tries to find a direct route. Members do not have to change their home router.
- Its makers say about [9 in 10 situations](https://docs.iroh.computer/concepts/relays) allow a direct connection. A [study of another network](https://arxiv.org/pdf/2604.12484) measured about 70%. We must measure our own members.
- The free public relays are limited and meant for testing. **The first release needs our own small relay.**
- Two computers without a direct route work next to each other only if there is no better path. The relay helps to connect and is not meant to carry model data all day.
- **Built so far:** each pair of computers has one encrypted connection. One of the two must be reachable at a known address, or both use a relay. The server puts the addresses of our relays into the signed list of members (`relays`), and the agent then also learns its own public address there. We do not run a relay yet, so this list is empty, and only computers in one network can meet with *Share my GPU*.

**Internet use for the 80B.** Each token sends about 8 KB to the next computer, or 4 KB when compressed.

| Work | Data per computer | Time at 20 Mbit/s upload |
|---|---|---|
| Six answers at once, 33 tokens a second in total | about 1 GB an hour | uses about 2 Mbit/s |
| Reading an input of 10,000 tokens | about 80 MB | about 33 seconds |
| The same, compressed to half | about 40 MB | about 16 seconds |

*Estimates.* Long inputs are common in coding, so compression is part of the first version. The engine already has it, but we must check that it does not change the answers. We suggest 20 Mbit/s upload as the minimum.

## 8. Joining, pausing and leaving

### 8.1 One install

| Step | What happens |
|---|---|
| 1. The member installs the extension | It contains the small agent program. **Nothing runs on the GPU yet** |
| 2. They register or log in on the website | They come back to VS Code, and the extension asks once, with a large **Share my GPU** button and a small *Not now* |
| 3. They press **Share my GPU** | The agent starts, checks the computer, and downloads the engine and one model part. They can code while it downloads |
| Or they press *Not now* | They can use the coding model without sharing, free with a **daily limit** (decided), when there is spare power. The panel shows how much is left, with a small link to share. The size of the limit is not chosen yet |
| 4. They close VS Code | **Sharing continues.** The tray icon stays |
| 5. They turn the setting off, or press *Stop* | Sharing stops and the GPU memory is free |

**Why we ask during setup:** yucelz expects that almost 90% of members would forget a switch hidden in the settings.

Sharing is still **off until the member presses the button** (proposed). A coding extension that used the GPU without asking would look like hidden crypto mining, and could be removed from the Marketplace.

**One package for each system.** VS Code supports [separate packages](https://code.visualstudio.com/api/working-with-extensions/publishing-extension.md) for Windows and Linux under one name, and gives each member the right one. We keep the engine and model parts out of the package, because they are large.

**How sharing survives closing VS Code**

- The extension copies the agent to vorqify's own folder and starts it from there as an independent program. If it ran from the extension's folder, Windows could block updates, because it does not replace a program that is running.
- Only one agent runs, even with several VS Code windows open. They all talk to it through a private channel on the same computer.
- **To test early:** one [old report](https://github.com/microsoft/vscode/issues/90351) says Windows closed such a program together with VS Code. A VS Code developer could not repeat it. We test this in step 1.

**What happens when**

| Event | Result |
|---|---|
| VS Code closes | Sharing continues |
| The computer restarts | Sharing starts again when VS Code is next opened (proposed). Starting at login can be an option later |
| The extension is updated | The old agent finishes its questions and stops, then the new one starts |
| The extension is uninstalled | VS Code runs our [clean-up script](https://code.visualstudio.com/api/references/extension-manifest), but **only after VS Code restarts**. It stops the agent and removes the engine and model parts |
| The extension is uninstalled or switched off, and the script does not run | The agent stops by itself if the extension has not started for 7 days (proposed). If the extension is no longer installed, it also removes its files. *Stop* in the tray works at once |
| VS Code works on another computer, over SSH or WSL | The extension runs on the member's own computer, so the right GPU is used |

**Built so far, on Linux:** the button, pause, stop, the two choices for when to share, sharing after VS Code closes, and starting again when VS Code opens after a restart. Logging out also stops sharing, because the computer belongs to the account. After an update, the new agent replaces the running one, and one that hangs is closed. The 7 days count only while the computer is on. The clean-up after uninstalling works, in our test at the third start of VS Code. What is missing is deleting the files when the clean-up script never runs.

**The tray icon** is part of the agent (`crates/agent/src/tray.rs`), so it is there exactly as long as the agent runs. Its menu shows the same state as VS Code, and has *Pause for 1 hour*, *Pause until I resume* or *Resume*, and *Stop sharing*. After *Stop sharing*, VS Code does not start it again by itself. The icon is pale while the card rests. It has no button that opens VS Code, because a program started by the agent would be locked away from the owner's files too. Ubuntu and KDE show such icons. Plain GNOME shows none without an extension, and sharing works there without the icon.

VS Code does not tell us when someone only switches the extension off. So the extension explains that **Share my GPU** is the switch that stops sharing.

### 8.2 Joining

**An account comes first,** before coding or sharing. **Decided:** the extension has *Register* and *Log in*, and both open the vorqify website. There are no invitations and no special steps for the first members.

1. The extension opens the website in the browser. The member registers or logs in there, so the extension never sees the password.
2. The website sends the browser back to VS Code with a code that works once and only for a short time. VS Code lets an extension [receive such links](https://code.visualstudio.com/api/references/vscode-api).
3. The extension swaps the code for a login key and keeps it in VS Code's secret storage. An extra secret from step 1 must match, so a stolen code is useless.
4. If the browser cannot open VS Code, the website shows the code to copy.

**Built so far:** all four steps, on one computer. The code works once, for 5 minutes. The login key can use vorqify but cannot change the account, stops after 90 days without use, and can be removed in *My account*. A new password removes it too.

The website is its own project, `vorqify-website`, and has the pages for email confirmation and forgotten passwords too. `vorqify-server` keeps the accounts and checks the logins. Its address is not chosen yet.

**On the registration page:**

- One required checkbox for the **user agreement** and the **privacy notice**. Each opens in a pop-up. The server records which version was accepted and when, and asks again if the terms change in an important way.
- A lawyer must write or check both texts before the first members join.

**Then sharing:**

1. **Press *Share my GPU*.** The safety note from section 6.4 is next to the button. The extra rules are below it: share only a computer you are allowed to use, and do not read or change other members' questions. Sharing also uses electricity and internet.
2. **Check:** card, driver, free GPU memory, disk space, upload speed, and delay to other members.
3. **Speed test:** a small model runs for about a minute. This shows that the GPU works and how fast it is. Section 8.5 has the minimum.
4. **Confirm:** the extension shows the download size and about how much internet sharing uses. One button starts it with the normal choice, *When I'm not using my computer*. It can be changed there or later.
5. **Get a part:** the server gives the computer the part with the fewest copies near it.
6. **Download** only that part. It can stop and continue. For the 80B, an 8 GB card needs about 6 GB.
7. **Load and test** one question, then join the group.

**How only one part is downloaded:** in the 80B test, every computer needed the full 48.4 GB file. Now we use the original model file, where its makers or others have already published it, and each computer asks the web server only for the pieces it needs. It writes them to the same places in a file of its own. The rest of that file stays empty and takes no space on the disk. The engine reads only its own part, so it needs no change.

We publish only a small description of the model: which pieces each part needs, the fingerprint of every piece, and the engine's settings. We sign it, so neither the web server nor vorqify-server can change a model. We make it once per model, on a computer with the full file. The code is in `crates/model/`.

**Built so far:** steps 1, 2, 3, 5, 6 and 7. The code is in `crates/agent/`, `extension/` and vorqify-server. Step 4 does not show the download size before it starts, only during the download. The part is chosen by the number of copies and the free memory, not by distance yet. The upload speed and the delay to other members are not checked yet, and joining does not ask a test question first. The result of the speed test is kept, so it runs once for each card.

### 8.3 States

```
 Off -> Checking -> Downloading -> Loading -> Ready <-> Working
                                      ^         |          |
                                      |         v          v
                                      +------ Paused <- Leaving
```

*Paused* includes waiting for the owner to leave the computer. The screens call that *Waiting*. Any state can also move to *Problem*, which shows a clear message and what to do.

### 8.4 When the owner needs the GPU

| | What the app does | Time |
|---|---|---|
| **Stop now**: the button, a game, or another heavy GPU program | Tells its neighbours, closes the engine and frees the GPU memory. Other copies take over | Goal: 2 seconds |
| **Leave politely**: update | Takes no new questions and finishes the running ones | Up to 60 seconds |
| **The computer shuts down** | Works like *Stop now*, so that nobody waits for us | Goal: 2 seconds |
| **The owner needs the internet**, for example for a video call | Sends slowly. New questions take other copies, if there are any | Goal: 5 seconds |
| **The owner comes back**, with the normal choice | Works like *Stop now* | Goal: 2 seconds |
| **Back again** | Waits until the GPU is free for 5 minutes, then loads the part from disk | Depends on the disk |

**Built so far, on Linux:** *Stop*, *Pause*, both sharing choices, and stopping for other programs on the card and on battery. The code is in `crates/agent/src/owner.rs`.

- **Is somebody there?** The agent asks the desktop twice a second how long nobody has touched keyboard or mouse. This works with GNOME, the normal desktop of Ubuntu. On other desktops it cannot see this, so it shares only with *Always*, and says why.
- **Is the card needed?** The NVIDIA driver tells every second how much each program uses the card. If others use more than 25% of its full speed for 2 seconds, the agent leaves the card, and comes back 5 minutes after they have stopped (both numbers are proposed). Programs that only draw the desktop do not count. On yucelz's computer an empty desktop used 35% of the time, but of a card that ran slowly to save power (measured). The log on this computer says which program it was. Inside a container the agent cannot tell the programs apart, so there it does not look.
- **While the owner is there,** it still downloads the engine and its part, and runs the short speed test, so that it can start as soon as they leave.
- **Is the card too hot?** From 85 °C for 10 seconds the agent leaves the card, and comes back when it has cooled down to 70 °C (both numbers are proposed).
- **Leaving politely:** `vorqify-agent leave`, or `{"do":"leave"}` from the extension. The other computers hear that this one is full, and it refuses new questions. When its answers are finished, or after 60 seconds, it ends. Answers that take longer go on with other copies.
- **Does the owner need the internet?** The upload matters, because it is the narrow side at home. Once a second, the agent compares what the whole computer has sent with what it sent itself. If the rest stays above about 0.5 Mbit/s, the owner needs the connection. Then the router sends at most 2 Mbit/s for all questions together, and tells the others to prefer another copy. After 30 quiet seconds it goes back to normal (all three numbers are proposed). It sees only how much is sent, never what or where to.
- **What it does not notice:** a call without a picture sends too little. Also, another computer at home can use the same connection. A long question could disturb these calls for some seconds.
- **Not built yet:** Windows.

**Still the plan:**

- **How it notices:** a full-screen program, or another program using much of the GPU or its memory. Windows and Linux need different code here, so this must be tested on each.
- **Internet:** there is no limit to set. How well the app notices a real call must be tested. Section 7 has our estimates of the use.
- **Sleep:** the app does not keep a computer awake unless the owner agrees.
- **Laptops:** sharing stops on battery.
- **Heat:** sharing pauses if the card is too hot. The app decides this itself, so there is no setting.

### 8.5 How much a member shares

**Decided:** there is no percentage slider. Each answer passes through a chain of computers, so one that gives only 5% of its speed would slow down everyone in its chain. Members choose *when* to share, not how much:

| Choice | What happens |
|---|---|
| **When I'm not using my computer** (normal) | vorqify gets the full GPU after 5 minutes without keyboard or mouse (the time is proposed). It stops when the owner comes back |
| **Always** | It also works in the background while the owner uses the computer. Games and heavy GPU programs still come first |

With the normal choice, a member's own GPU is usually **not** sharing while they write code. Other members' computers answer them then.

**The minimum**

| | Minimum | If it is not enough |
|---|---|---|
| **Free GPU memory** | About 6 GB for one part of the 80B, so a card with 8 GB or more (estimate) | "This computer can't share yet", with the reason. Nothing is downloaded. The member can still ask for code, with the daily limit |
| **Speed** | Measured by the speed test. **The number is open until the 6 GPU test** | The computer gets background work instead of live answers. If it is too slow for that too, it sees the same message |

A computer with only background work is placed in a chain with others like it, so it does not slow down live answers (proposed).

**Fair credits.** **Decided:** credits and the place in the queue come from **checked work that was done**, not from the switch being on. Someone who turns sharing on but does almost no work gets almost nothing for it.

**To test:** noticing that the owner is away works differently on Windows and on each Linux desktop.

## 9. The link to vorqify-server

The app always opens the connection, so members do not need to open ports.

| App to server | Server to app |
|---|---|
| Link this computer to an account | Accepted, or the reason why not |
| Check and speed test results | Which part to hold, and its file list |
| Every 10 seconds: state, free places, delays | The signed list of group members |
| Words of an answer (leader only) | A question (leader only), or cancel |
| A record of the work done | A new app version is available |

**Who decides what**

| vorqify-server | vorqify-app |
|---|---|
| Accounts and permission to join | The owner's limits, which always win |
| Which computers form a group, and who holds which part | The path of each question inside the group |
| The queue: which question goes next, and the daily limit for members who do not share | Recovery during an answer |
| Counting and checking work | Recording work |

**Work records** hold the question's number, the part, the token count and the time, **never any text**. Both sides of each step sign the record, so the server can compare them.

**If the server is down,** new questions stop. The computers keep their parts loaded and connect again when it returns. We accept this in the first version.

**How the list is fetched:** the app sends its public key, the time and the number of its last list, signed. The server answers with the new list, at once if something changed and otherwise after about 20 seconds. So a change reaches everybody in moments, and the list is always fresh. The exact messages are in `crates/network/src/members.rs`, and vorqify-server can use the same code.

**How orders work:** every 10 seconds, and at once when something changes, the agent sends a signed report: its state, the card, free memory, the result of the speed test, and where other members can reach it. The server answers with a signed order: test your speed, hold this part, or wait, with the reason. If the server is away, the last order still counts. The messages are in `crates/messages/`, a small package that vorqify-server can use too.

**Built so far:** vorqify-server links computers to accounts, gives them their parts, and keeps the signed list. It also hands out the questions. Work records are not built yet. A small stand-in in this project's tests plays the server's role when we test the router alone.

**How questions travel:** a computer with the first part asks the server for a question, and the server waits with its answer until there is one. So the computer always opens the connection, and members do not need to change anything in their router. The computer then sends the new words, and again as soon as the server has them, about as fast as the model writes. Each message is signed. The reply says whether somebody still waits for the answer. If the computer leaves, or sends nothing for 2.5 seconds, the server gives the question and the words so far to another one. The messages are in `crates/messages/src/questions.rs`.

## 10. Files and updates

| What | Windows | Linux |
|---|---|---|
| Settings, records, logs | `%LOCALAPPDATA%\vorqify` | `~/.local/share/vorqify` |
| Model parts | The same place, or a disk the owner chooses | The same |
| Install | The VS Code extension | The same |

- **One agent on each computer.** A second one with the same folder refuses to start.
- **Watching and stopping:** the agent has a private socket in its folder that only the owner can open. The extension gets the state there, with a new line at each change, and can send *Stop*. The messages are described in `crates/agent/src/control.rs`.
- **If the agent crashes,** a small guard program stops the engine, so the card is not kept busy.
- **Logs** hold events and numbers, never questions or answers. They stay on the computer unless the owner sends them.
- **Uninstall** removes everything, including model parts (section 8.1).
- **App updates** come with the extension. If a new agent does not start, the old one returns. A computer whose agent is too old gets no work until VS Code is opened and updates it.
- **Engine updates** are downloaded by the agent itself, so they also work while VS Code is closed. A new version changes one whole group at a time, because versions cannot be mixed.

**Windows and unknown programs:** the Marketplace signs the extension, but not the agent inside it for Windows. The usual download warning may not appear, because VS Code installs the files and not a browser. Virus scanners and stricter Windows settings can still block an unsigned program. We must test this. [Microsoft lists the ways to sign](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/code-signing-options):

| Choice | Cost | Limit |
|---|---|---|
| [SignPath Foundation](https://signpath.org/terms) | Free | Open-source projects that are already released and have some reputation |
| Microsoft's signing service | About $10 a month | Individuals only in the USA and Canada |
| Normal certificate | About $150 to $300 a year | Available everywhere |

The first members can start without a signature if the test goes well. **We need one before the public launch.**

**The Marketplace** [scans every version, runs it in a test computer and watches for unusual behaviour](https://code.visualstudio.com/docs/configure/extensions/extension-runtime-security). If it blocks an extension as harmful, VS Code removes it from every computer. To lower that risk, sharing is off at first, the description says clearly what the program does, the tray icon is always visible, and the code is public. The first members can also install the extension from a file.

## 11. Testing without a Windows computer

| Where | What we test | What it cannot show |
|---|---|---|
| **Ubuntu computer** | Everything on Linux. Its GTX 1660 Ti (6 GB) is below the minimum for sharing, but it can run small models for real GPU tests | Windows, big models |
| **Mac** (Intel, 16 GB) | The router between two different real computers. The engine runs on the processor, in a Linux container | NVIDIA, Windows, GPU speed |
| **GitHub's Windows computers** | Every change: build, all tests, and a tiny model in 8 parts without a GPU | GPU, games, sleep, real homes |
| **Windows in a virtual machine** on the Ubuntu computer | Extension install, tray icon, closing VS Code, update, uninstall, firewall | GPU, in a normal setup |
| **A real Windows computer with an NVIDIA card** | Loading, speed, freeing GPU memory, noticing games, sleep | |

- **The Intel Mac** (checked in the engine's release list and scripts, not tried on a Mac): there is no ready engine for it, with or without its graphics card. Its build scripts know Intel Macs, but nobody seems to release or test that, so building it could fail. The simplest way is Docker with Ubuntu 24.04 and the released Linux engine, on the processor only. A tiny model is enough for the connection test. If that fails too, the Mac runs only our router, and still tests the connections.
- **GitHub cost:** the project is public since 1 January 2027, so GitHub's normal computers are free for it. For a private project, Windows time costs [$0.010 a minute](https://docs.github.com/en/billing/reference/actions-runner-pricing) and Linux $0.006. A free account includes [$12 a month](https://docs.github.com/en/billing/managing-billing-for-github-actions/about-billing-for-github-actions), enough for about 75 runs with 10 minutes on each. GitHub's GPU computers need a paid organisation plan, so we do not count on them.
- **The engine on Windows:** Mesh LLM says that [NVIDIA cards work on Windows](https://github.com/Mesh-LLM/mesh-llm). Skippy publishes Windows versions for NVIDIA cards, but its notes say they are not yet tested with real answers. We found no statement about *split* models there, so we must test that ourselves.
- **When:** yucelz decided that Windows checks wait. We build and test on Ubuntu and the Mac first. A Windows problem would then show up late, which is the price of moving faster now.
- **The last row is the gap.** The best answer is a first member with a Windows gaming computer. The other is renting one for a few hours, which needs a price and a separate yes.

**Rule: no Windows release until it passes on a real Windows computer with an NVIDIA card.**

### Kinds of tests

1. **Router logic alone,** with a simulated clock and network. We can lose any computer at any moment, thousands of times, in seconds.
2. **Tiny model, real engine,** 8 parts with 3 copies. These are the tests our Python router already passes.
3. **Bad behaviour:** wrong keys, old lists, broken messages, changed files.
4. **Real computers:** first Ubuntu and Mac, then rented GPUs, then members' homes.

## 12. Order of building

Each step ends with something we can see working.

| Step | What we build | Done when |
|---|---|---|
| **1. Engine check** | Try the current Skippy version with our test router on Ubuntu, then on a real GPU. Prepare a model in separate parts. Test with a tiny extension that a program keeps running after VS Code closes | We know which version to use, and that sharing survives closing VS Code on Ubuntu |
| **2. Router core** (done) | Path choice and recovery in Rust, one router per computer | It passes all the tests of the Python router, and thousands of simulated losses |
| **3. Real connections** | iroh, computer keys, and the signed member list | A tiny model answers across the Ubuntu computer and the Mac, and a stranger is refused |
| **4. Agent** | Checks, downloads, engine start and stop, pause and limits, from the command line | A new computer joins with one command on Ubuntu |
| **5. GPU test** | The 80B on 6 rented GPUs with our router, two copies of each part | Answers continue after losing any part except the first, with a pause under 10 seconds at 1,500 tokens |
| **6. Extension and Windows** | The extension with the code chat and the sharing part, the tray icon, updates and uninstall. Then all the Windows checks | One install works on Ubuntu and on a real Windows computer with an NVIDIA card |
| **7. First members** | Link to the real vorqify-server. Members' cards do practice repairs first (P1) | About 10 members run it for two weeks |

**Steps 5 and possibly 6 cost money,** and each needs its own yes. If step 6 shows that splitting does not work on Windows, we stop and decide together: help fix the engine, or release Linux first.

**The code chat came early.** A test version of the extension already has login and code chat. The panel is our own, as in the approved screens. It asks through vorqify-server, which checks the key, counts the question for the daily limit and passes it on. A small model on the same computer answers. It can also share the computer's NVIDIA card on Linux (section 14). The extension:

- sends the question, the last two questions with their answers, and the file shown next to the question or its selected lines
- does not send questions or files that look like they contain a password or key. This finds common forms only
- finds the place for the model's code by comparing it with the file, because small models do not always return exactly what was asked
- changes the file only after *Accept*. The chat never runs the model's code. The small agent (`src/fix.ts`) runs the project's tests with it, only after *Accept and run the tests*

[How to try it](../tests/local/README.md).

### Folders

```
vorqify-app/
  docs/ARCHITECTURE.md   this document
  docs/TASKS.md          the task table
  crates/
    router/              path choice and recovery, without any network code
    network/             iroh connections, keys, messages between routers
    messages/            what the agent and vorqify-server tell each other
    engine/              the six commands, and the Skippy version of them
    model/               splits a model into parts, and downloads one part
    agent/               the background program and the command line
  extension/             the VS Code extension, in TypeScript
  tests/                 the stand-in server
  prototype/             the Python test router, and the tests with the real engine
```

### The four projects

**Decided:**

| Project | What it is for | Who can see it | Status |
|---|---|---|---|
| `vorqify-app` | The VS Code extension and the GPU sharing program | Public since 1 January 2027 | Exists |
| `vorqify-server` | Accounts, credits, the network and the admin page | Private | Exists |
| `vorqify-website` | Main page, public dashboard, *Register* and *Log in* | Private now | Exists, first version with made-up data |
| `vorqify-training` | Building our own model | Private | Created when we start the model |

## 13. Choices that need a yes

| # | Choice | Proposed |
|---|---|---|
| 1 | Platforms | Develop on Ubuntu, and release for Windows and Linux together |
| 2 | Cards | NVIDIA with 8 GB or more |
| 3 | Engine | Skippy only, not the full Mesh LLM app |
| 4 | Questions and answers | They pass through vorqify-server, which does not store their text in its logs |
| 5 | Minimum upload | 20 Mbit/s |
| 6 | Order of building | As in section 12, starting with the engine check |
| 7 | Sharing at first | Asked right after sign-in, and off until the member presses the button |
| 8 | After a restart | Sharing starts again when VS Code is opened |
| 9 | Extension gone or switched off | The agent stops after 7 days without it |
| 10 | Personal files | The system blocks the sharing program from them wherever our tests show it works |
| 11 | Agreement | One checkbox on the registration page for the user agreement and privacy notice |

Approving this document means yes to all eleven, unless you say otherwise. It does not approve any spending.

### Bigger models: Mixture of Experts (to be tested)

**Noted for later by yucelz:** test Mixture of Experts (MoE) models for the bigger models of the future. Nothing about this test is approved or planned in detail yet.

An MoE model consists of many small groups, called experts, and uses only a few of them for each word. The 80B that we tested over three countries is one: only about 3B of its 80B parameters work on each word. So each word needs little computing, but all experts must still be in GPU memory.

- **How we split them:** by layers, like every other model. All experts of a layer stay on one computer. Spreading them over the internet would add many trips for each word, and the network is already the slow part (measured).
- **To be tested:** how speed, memory for each part, and the number of computers change with MoE models that are bigger than 80B.

### What we still do not know

| Question | Answered in |
|---|---|
| Does a split model work on Windows with NVIDIA cards? | Step 6 |
| Does sharing continue on Windows after VS Code closes, and does Windows allow the unsigned program? | Step 6 |
| Does the GPU still work when the sharing program is locked away from personal files? | Ubuntu in step 4, Windows in step 6 |
| How fast must a computer be for live answers? | Step 5 |
| Can different card types replace each other during an answer? | Step 5 |
| How well does it work on real home internet? | Steps 3 and 7 |

## 14. Test results so far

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

### The newest engine, Skippy 0.80.18

On 27 December 2026 we repeated the three-copy tests with the newest engine, without changing the router. **Every answer finished,** again without a GPU.

| Conversation so far | App closed | Computer frozen | First part lost |
|---|---|---|---|
| About 25 tokens | 0.5 s | 1.9 s | 1.8 s |
| About 430 tokens | 1.5 s | 2.8 s | 8.4 s |
| About 1,560 tokens | 4.3 s | 5.7 s | 12.2 s |

We also ran a bigger model (Qwen3 1.7B) in 3 parts with 2 copies. Answers survived losing each part, with pauses of 1.8 to 2.7 s on this slow computer without a GPU.

### Losing parts on a real GPU

On 27 December 2026 yucelz ran `prototype/gpu_check.sh` on an Ubuntu 24.04 computer with a GTX 1660 Ti (6 GB). It ran Qwen3 1.7B in 3 parts with 2 copies each, so six engines shared one card. The delay between parts was simulated.

| | No delay | 30 ms for each trip |
|---|---|---|
| One question | 120 tokens a second | 9.5 |
| Six at once, total | 147 | 47, about 5 times more |
| GPU busy with six, at most | 100% | 38% |

| Closed during an answer, 30 ms for each trip | Longest pause | Text |
|---|---|---|
| Middle part | 0.4 s | Same |
| Last part | 0.6 s | Same |
| First part | 0.7 s | Different, but complete |

- **Every answer finished.** This is our first proof of recovery while a real GPU is answering.
- **Stopping the engines freed the GPU memory in 0.6 s,** from 4,684 MiB back to 115. Our goal is 2 s.
- **Room for conversations costs much memory.** With 2,048 tokens for each of six questions, the six engines did not fit on the card. With 512 they did.
- **The first part is still the weak spot.** The connection to the user broke, and the test had to ask another copy to continue. The Rust router and the server must handle this without the user seeing an error.

This was one card and short answers. Different cards and long conversations are still open.

### The router in Rust

On 27 December 2026 we built the real router, one for each computer and without a centre. Three kinds of tests passed:

- **Path choice:** in 3,000 made-up groups it always found the best path, compared with trying every path.
- **Recovery in a simulation:** 16,000 made-up groups lost 83,064 computers in the middle of answers. Computers closed, lost power, froze or lost only their engine or their connections, sometimes all copies of a part together. **Every answer was right to the last word.** The simulation leaves out losing the first part on purpose, because the wording can change then. That has its own tests.
- **The real engine** with 8 parts and 3 copies, on one computer without a GPU. All failure tests of the Python router passed, and new ones: only the engine stops, all seven parts after the first stop together, and the first or the last part freezes.

Longest pause, measured like the tables above. "Closed" now means that a whole computer is gone, engine and router:

| Conversation so far | Computer closed | Computer frozen | First part lost |
|---|---|---|---|
| About 25 tokens | 0.5 s | 1.9 s | 2.1 s |
| About 430 tokens | 1.6 s | 3.0 s | 8.7 s |
| About 1,560 tokens | 3.5 s | 4.8 s | 12.4 s |

**When the first part leaves, the user no longer sees an error.** A stand-in for vorqify-server holds the user's connection and moves the question to another first part. The user sees a pause, and the wording can change.

Not covered: recovery with the Rust router on a real GPU.

### Encrypted connections

On 27 December 2026 the routers got encrypted connections. All of this was still on one computer:

- A stranger with an unknown key is refused. A computer that pretends to be a member, without that member's key, is not trusted.
- A restarted computer is found again, and two computers can meet through a relay of our own.
- **Finding a direct way needs more than a relay that only passes data on.** The relay must also tell a computer its public address, over UDP on port 7842. With the ready program `iroh-relay` (1.7.0) on the same computer and `enable_quic_addr_discovery = true`, all 30 connections in `join_test.py` started at the relay and became direct, also inside the lock. It also worked with a made-up round trip of 300 ms. In the test with rented computers and the free public relay, none of these questions succeeded, and everything stayed on the relay. We do not know why: packets from its port 7842 did reach the computers. So our own relay must be tested between real networks.
- **Only the relay needs a fixed address.** A member's computer uses any free port that the system gives it. The relay normally has the ports 443 (TCP) and 7842 (UDP), and a certificate for its name. Others work, too: the server's setting is then `RELAYS=https://relay.example.com:8443?udp=9000`.
- **On 28 December, 6 made-up homes met at our own relay,** on one computer, with the real server and a tiny model (`tests/rented/homes.py`). Each home had its own router, and all had the same address inside, like real homes. The relay used other ports than the usual ones.

  | Routers of the two homes | How they reached each other |
  |---|---|
  | Two usual ones | Directly, all 6 pairs |
  | One strict, which uses a new port for each other side | Through the relay |
  | One that lets no UDP out | Through the relay's HTTPS port |

  When the relay's UDP port was closed, everything went through its HTTPS port, and answers worked. When the relay ended, direct connections stayed. A running answer first paused for 30 seconds, because a computer that was cut off kept its question and took new ones. Now it takes none, and gives a question back after 3 seconds. The pause was 5.1 seconds when that computer had the question, and 1.4 when only a later part was cut off. If all copies of a part need the relay, nobody can answer until it is back. Real home routers can behave differently, and a strict router with a tiny model says nothing about the speed of the 80B through a relay.
- **Only our members may use the relay.** It asks vorqify-server about each computer (`relay/relay.toml`). The test with 6 made-up homes also passed with these settings. A refused computer tries again by itself, at least every 32 seconds or so, and gets in when it is allowed again. A connection that is already open stays open.
- **On 28 December, 4 rented cards in Norway, France, Romania and Bulgaria used our own relay in Poland,** on the real internet, with a small model in 3 parts. It cost $0.26.
  - The relay worked, with the access check and on random ports. One answer had about 7.5 words (tokens) a second, and two at once 6.7 each. With the free public relay and the 80B it was 4.5.
  - **None of the 6 connections became direct.** Rented cards are in containers, and the server under them also takes packets that nobody has asked for. When such a packet comes first, Linux gives the container another port than the one the others know. We could not look into the rented servers, but with this one difference our made-up homes also stay on the relay, and without it they connect directly. Home routers normally drop such packets.
  - **When the relay ended, nothing answered any more,** because nobody had a direct way. So we need at least two relays before many members depend on them.
  - **Two relays work.** Tested later that day on one computer, with two made-up homes that let no UDP out, both relays stopped one after the other: the homes were connected again through the other relay after 2.3 seconds each time. Before, it was 6.5 seconds, because they waited until the silent connection was given up.
  - Without the relay's UDP port, all data took HTTPS, with the same speed.
  - The engine ran on all four cards inside the smaller lock of the security check.
- **The same day, yucelz's two computers used our own relay,** on a rented machine in the UK. The Ubuntu computer was at home, and the MacBook moved from the home Wi-Fi to a phone hotspot (`tests/home`).

  | MacBook | Connection | Round trip | One question | Six questions together |
  |---|---|---|---|---|
  | Home Wi-Fi | direct | 6 ms | 38.5 tokens a second | not valid, it left the Wi-Fi during this |
  | Phone hotspot | through our relay | 155 ms | 7.6 | 41.9 |

  - All answers were complete, also while the MacBook changed its network. It was gone for 7 and 10 seconds.
  - **On the hotspot there was no direct way this time.** On 27 December, with the free public relays, there was one (22 ms). Our relay does its part: `tests/home/check_relay.sh` shows that it tells a computer its public address. So the phone network is a likely reason. The other one: the MacBook was on the hotspot for less than a minute, and the engine runs there in a container, which does not notice at once that the network has changed. We did not find out which.
  - Still open: two homes with ordinary home internet, and our relay.
- `join_test.py` also passed when the list held no addresses, only a relay (`VORQIFY_RELAY=1`). The relay ran on the same computer. Real home routers, and a relay of our own on the internet, are not tested with the agent yet.
- **All failure tests with the real engine passed again,** with 24 routers. Each router used about 3% of a processor core and 17 MB of memory.

| Conversation so far | Computer closed | Computer frozen | First part lost |
|---|---|---|---|
| About 25 tokens | 2.0 s | 1.9 s | 1.7 s |
| About 430 tokens | 2.8 s | 2.7 s | 8.4 s |
| About 1,560 tokens | 4.8 s | 4.9 s | 12.3 s |

**A closed computer now takes about 1.3 s longer to notice, like a frozen one.** Before, the system reported a closed program at once. Encrypted connections do not, and neither does a real computer that loses its power or internet. When the app is closed normally, it says goodbye first.

### The signed member list

Also on 27 December 2026, with 24 routers, the real engine and a stand-in for the server, on one computer:

| What we did | Result |
|---|---|
| Removed a member during an answer | All others cut it off after 0.2 s. The answer continued after 0.4 s, with the same text. The member could not come back by itself |
| Put it back on the list, as the only copy of its part | It helped again |
| Stopped the server | Answers continued with the last list |
| Replaced the server with a false one | Its lists were refused. When the last real list ended, all routers closed their connections and said why |
| Started the real server again | All were connected again after 7 s |

Lists were valid for only 12 seconds in the last three tests, so that we did not have to wait 10 minutes.

The simulation now removes and adds members too: 8,000 made-up groups, 43,394 losses, every answer right. **It found a mistake that is now fixed:** a computer that lost only its connection to the leader told the others that the question was over, although the leader was still there.

Not covered: a real server over the internet, and members whose clock is wrong.

### Saved data in files

- **262 MB of saved data needed 10 MB of memory** in a test of our own. That is as much as two questions with 16,000 tokens each on the 80B. One computer sent everything again to another one, whose engine took only a quarter of it in that time.
- **With the real engine** and six long questions, the routers used 35 to 51 MB instead of 70 to 76 MB. Without any question they use 17 MB. Most of the rest is memory that the system had not taken back yet.
- **The pauses did not get longer.** All failure tests passed again, for example 4.7 s after losing a computer at about 1,560 tokens (4.8 s before).
- A saved file showed nothing of the question in it, and could not be opened with the key of another start.

Not covered: Windows, and slow hard disks.

### A model in separate parts

`prototype/parts_test.py` downloads every part by itself from a web server on the same computer, and gives the engine nothing else.

| Model | Split into | Whole file | Each part |
|---|---|---|---|
| Tiny model | 8 parts, 3 copies | 105 MB | 9 to 42 MB |
| Qwen3 1.7B | 3 parts, 2 copies | 1,107 MB | 301 to 539 MB |

- **The answers were the same** as with the whole model, for six questions one after the other. Six at the same time all finished.
- **Every download was stopped in the middle** and continued. The web server also closed every connection after 30 MB.
- **Each part took only its own size on the disk.**
- A damaged piece is repaired by downloading that piece again. A changed file on the web server is refused, and so is a description that is not signed by us.

In these models the first and the last part both need the same large table of words, which makes them bigger than the others.

Not covered: a real download server on the internet, the 80B, models that are published in several files, and Windows, where the empty places may need an extra step to take no space.

### New computers join with one command

`prototype/join_test.py` starts a small group on one computer, and then three agents, each like a new member's computer. We used the tiny model in 3 parts, **without a real graphics card**. The first agent saw a made-up one. The last 7 runs were all good:

| What happened | Result |
|---|---|
| A new computer starts with nothing | It answers for the group after about 10 s: speed test, download on the same computer, loading |
| A card with too little memory | It waits, and downloads nothing |
| Two old computers leave in the middle of an answer | The new ones take over after 2 to 3 s, with the same text |
| The engine crashes | It works again after 3 to 4 s |
| The agent crashes | The engine stops at once. Started again, the agent holds the same part after about 2 s, without a new download |
| Only new computers are left | The same answer as before |
| *Stop* | The engine is gone within 1 s |

The test found two mistakes, both fixed: neighbours refused a computer that came back within 6 seconds, and after an engine crash the old connections stayed and fought with the new ones.

Not covered: a real card ([a test for it](../tests/join/README.md) is ready), the released engine downloaded by the agent itself, and Windows.

### The owner comes first

`prototype/owner_test.py` uses the real agent and engine, with a stand-in desktop and a made-up card. "5 minutes" were 5 seconds in this test.

| What happened | Result |
|---|---|
| The owner comes back during an answer | The engine is gone after 0.2 s. Another copy finishes the same text, with a pause of 0.5 s |
| A game starts | The engine is gone after 2.3 to 2.9 s, because a short peak must not count. The goal was 2 s |
| *Pause*, or back from *Always* to the normal choice | The engine is gone at once |
| The owner leaves | It answers again after about 1 s with the tiny model |
| A video call starts (made up, 3 Mbit/s) | Noticed after about 1 s. The running answer goes on, a new question takes the other copy |
| The call ends | Noticed after about 30 s, as planned |
| *Leave politely* during an answer | The answer is finished here, without a pause. A new question takes the other copy. The agent ends 0.1 s after the last answer |
| The agent starts again | It remembers the choice |

Not covered: a real desktop, a real card with a real game, and how long loading a 6 GB part takes.

### Locked away from personal files

`crates/agent/tests/lock.rs` starts a program inside the lock of the engine, which tries what a harmful engine would try. The same attempts work without the lock.

| Attempt | Result |
|---|---|
| Read its part of the model, use its own folder, talk to our router | Works |
| Read, list, create, change or delete other files | Refused |
| Look into the memory or settings of other programs of the owner | Refused |
| Start a program from another folder | Refused |
| Connect to anything but our router, by any kind of connection | Refused |
| Talk to the desktop | Refused |
| Use the owner's key ring, or get more rights | Refused since the [security check](SECURITY-CHECK.md) of 28 December 2026 |

`join_test.py` and `owner_test.py` passed inside the lock too. If somebody kills the agent and its guard, the system stops the engine.

The first try on yucelz's NVIDIA card, still without the lock, showed that the card joins and writes 147 tokens a second in the speed test. Then the test stopped, because of a mistake in the test: it packed the engine without its libraries, so the engine downloaded 1.9 GB of them by itself, for two computers into the same folder. Now we tell the engine which libraries to use, and it never downloads any. We also found that the engine gave up if loading took more than a minute.

**A real card needs two exceptions.** On yucelz's GTX 1660 Ti the speed test first showed 19 tokens a second inside the lock, and 147 without it: NVIDIA's library did not start, and the engine quietly used the processor. The library gives its threads names in `/proc`, and opens a rare kind of local connection (`SOCK_SEQPACKET`) for itself. Both are allowed now, and nothing else of that kind: the desktop uses other connections. The agent also reports a problem if the driver does not list our engine on the card. `tests/join/card.sh` checks the card inside the lock in seconds.

On the processor, the engine started more threads than there were free cores. They got in each other's way, and a takeover sometimes took up to 21 s. With a fixed number of threads it took 1.6 to 2.0 s in 7 runs.

**With both exceptions, `card.sh` passed on that card** on 27 December 2026: NVIDIA's library starts inside the lock, and can use the memory of the card.

On 28 December it also passed inside the smaller lock from the security check, without shared memory.

Not covered: the speed of the engine on the card inside the lock, and Windows.

### Sharing from VS Code

On 27 December 2026 the whole way ran on one computer: a real VS Code, vorqify-server, three test computers, and the member's own sharing program. The model was Qwen3 1.7B in 3 parts. There was no NVIDIA card: the card was made up, and its engine worked on the processor.

| What happened | Result |
|---|---|
| *Share my GPU* | It downloaded 364 MB, one of the three parts, and then answered questions together with the test computers |
| *Pause*, *Resume*, *Stop sharing* | 0.1 s, 1.9 s, 1.1 s |
| VS Code closes | Sharing continues |
| The sharing program is killed, and VS Code opens again | Sharing starts again by itself |
| *Pause* or *Stop sharing* during an answer | The answer continues on the test computer with the same part. The longest wait was 2.9 s, because that computer was resting and had to load the model first |

**Losing the first part during an answer,** with vorqify-server handing out the questions, and two computers with that part. All answers ended with the same text as without a loss. Without a loss, the longest wait between two words was 0.1 s.

| What happened to the working computer | Longest wait |
|---|---|
| *Pause* or *Stop sharing* | 1.5 s and 1.4 s |
| Its engine crashed | 2.1 s |
| It was gone without a word | 3.7 s |

Not covered: a real card, a real desktop that tells when nobody is there, and computers in different homes that get their parts from the server.

### Two real computers

On 27 December 2026 yucelz ran the [home test](../tests/home/README.md) with an Ubuntu computer and an Intel MacBook. The tiny model had 3 parts, all on processors. The first and last part were on Ubuntu, and the middle part was on the MacBook, in Docker.

| | Connection | Round trip | One question | Six at once, total |
|---|---|---|---|---|
| Home Wi-Fi | direct | 4 ms | 24.2 tokens a second | 91.4 |
| Phone hotspot | direct | 22 ms | 38.5 | 91.0 |

- **The MacBook took part in every one of these answers.** No other copy of its part was running. In a rehearsal without the MacBook and without the spare copy, no answer came at all.
- **When the MacBook's Wi-Fi went off during an answer, the answer continued** after a pause of 1.0 s, with the same text. A spare copy on Ubuntu took over. The MacBook then joined the phone hotspot by itself, and the routers found each other again.
- **The engine runs on an Intel Mac** with Docker, on its processor.
- **Do not compare the two speeds for one question.** Each is a single answer of 60 tokens, and the round trip was measured once, before it. At 24.2 tokens a second each token took 41 ms, so something other than the 4 ms trip slowed it down. We do not know what. Wi-Fi delay that goes up and down is our guess.

The hotspot was an iPhone, which shares its mobile data. So that connection crossed the internet, and it was still direct. We did not check this on the phone itself.

Not covered: relays, slow uploads, and real GPUs in two homes.

### The 80B on three real GPUs

Three rented RTX 3090 class cards, each in a different country, ran Qwen3-Coder-Next with unmodified Mesh LLM 0.81.0. Round trips were 45 to 73 ms. There were no copies and no router.

| | Measured |
|---|---|
| One question | 9.6 to 11.9 tokens a second |
| Six questions at once, total | 31 to 33, about 3.0 to 3.3 times more |
| First word after an 8,000-token input | 3.3 s |
| GPUs busy with six questions | about 10% |

The network wait sets the speed, not the GPUs. More than six questions at once never loaded, so that is still open. These machines had much faster connections than most homes. Details, limits and scripts are in [prototype/gpu-test/](../prototype/gpu-test/README.md).

### The 80B on six rented GPUs, with our own programs

28 December 2026. Six RTX 3090 cards, 2 copies of each of the 3 parts, in Bulgaria (2), Czechia (2), Poland and Spain. The real sharing program, vorqify-server and Skippy 0.80.18. 200 tokens for each answer, unless something else is said.

| Questions at once | Places on each card | Tokens a second, each | Together | First word after |
|---|---|---|---|---|
| 1 | 6 | 9.9 to 14.7 | | 1.0 to 1.7 s |
| 6 | 6 | 8.5 | 43 | 0.9 to 1.4 s |
| 12 | 6 | 7.8 | 75 | 0.8 to 1.8 s |
| 24 | 6 | 7.7 | 74 | up to 34 s, because half of them wait |
| 24 | 12 | 7.2 | 132 | 0.8 to 4.0 s |
| 48 | 12 | 6.7 | 125 | up to 40 s, because half of them wait |

A long input of about 8,000 tokens: first word after 3.7 s. The cards were busy 1 to 17% of the time.

A card was killed while 6 answers were running, at about 1,500 tokens. All 18 answers finished:

| Part that was lost | Longest pause | Longest pause without a loss |
|---|---|---|
| 1 | 6.6 s | 0.3 s |
| 2 | 7.9 s | 0.6 s |
| 3 | 4.6 s | 0.6 s |

Only 5 of the 18 answers had exactly the same words as in the run before without a loss. We did not compare two runs without a loss, so we do not know how many differ for other reasons.

What went wrong first, and is fixed:

- The engine of every part except the first ended after 10 minutes, because the lock refused its connection to itself.
- All connections went through the free public relay, because no card learned its public address. That gave 4.5 tokens a second for one question, and six at once failed. With `--public`, 28 of 30 were direct. The other 2 were between the two cards in Bulgaria. Members at home cannot use `--public`, so they need row D4.

Not covered: home internet, and different card types in one group. How to repeat it: [tests/rented/](../tests/rented/README.md).

### Muse Glimmer 1.5 30B on three rented cards

28 December 2026. Three RTX 3060 cards with 12 GB, in Norway, the Netherlands and Sweden, with one part each and only one copy. Meta's own 4-bit file (15.7 GB), and room for 4 questions of 32,768 tokens. Each card used 8.0 GB. All connections were direct, through open ports.

| Questions at once | Tokens a second, each | Together | First word after, without thinking |
|---|---|---|---|
| 1 | 8.4 | | 1.5 s |
| 4 | 7.0 | 26 | 1.5 to 2.2 s |
| 1, with 8,000 tokens to read | 7.9 | | 15.2 s |

A tiny model on the same cards wrote 14 tokens a second, so about 70 of the 120 ms for each token are the way between the countries. The cards were busy 13% of the time with one question, and 43% with four.

The small agent and 6 projects in `tests/rented/broken/`, with 2 or 3 mistakes each, 4 projects at once. Every change was accepted:

| Most tokens for thoughts | Repaired | Usual time until the tests pass | Thoughts for a try |
|---|---|---|---|
| 0 | 5 of 6 | 101 s | 0 |
| 2,000 | 6 of 6 | 524 s | 440 to 1,650 |
| 4,000 | ended early | | 1,900 to 3,950 |

One easy question with thinking: first word after 49 s instead of 1.4 s. Four at once: 60 to 246 s instead of 1.5 to 2.2 s. None of these runs reached the limit of 2,000. Each setting ran only once with 6 projects, so the difference between 5 and 6 repaired projects proves nothing.

What we found:

- **During the run with 4,000 tokens, the card with part 2 (Norway) was lost while 4 answers were running, and nobody could take over.** For 6 minutes the first computer tried again every 2 seconds, and every link closed at once. The answers ended with an error. New questions about 6 minutes later found a path again. We do not know the reason: the log of the engine was not kept, and it was the same machine whose download had stood still. The test now also shows the warnings of the engine. With a second copy of the part, another computer should have gone on.
- The engine needs a processor with AVX. On an old Core i7 860 it ended without a word. The sharing program now says that the processor is too old.
- One download stood still at 80% for more than 6 minutes, and went on after a restart. We do not know why. The program now asks again when one piece needs more than 2 minutes, but we have not seen that help in a real case.

Not covered: home internet, a second copy of each part, and long conversations. It cost $0.85.

### Known weak spots

1. **Long conversations pause longer.** We estimate 13 seconds or more at 8,000 tokens. A second computer that follows along from the start could avoid most of the wait, but doubles the work for that part.
2. **The first part is special.** It holds the connection to the user. Losing it means reading the whole conversation again, and in 2 of 4 tries the wording changed. It should run on the user's own computer or a reliable one.

### Not tested yet

Connections between two different homes.

## 15. Validation steps

| Step | What | Result or goal |
|---|---|---|
| 1 | Move the test router into this project and tidy it | Done. The three-copy tests pass |
| 2 | 80B split over 3 GPUs in different countries | Done. Both goals met: 7 tokens a second for one question, and 3 times more in total with many |
| 3 | 80B with 6 GPUs, two copies of each part | Step 5 in section 12 |

## 16. Projects we learn from

| Project | Useful for | License |
|---|---|---|
| [Mesh LLM](https://github.com/Mesh-LLM/mesh-llm) | Engine and connections | Apache 2.0 |
| [Petals](https://github.com/bigscience-workshop/petals) | Copies, paths and recovery | MIT |
| [Shard](https://github.com/leyten/shard) | Several words per trip | Apache 2.0 |
| [Parallax](https://arxiv.org/abs/2509.26182) | Placing parts and choosing paths | Apache 2.0 |

If we copy code from any of them, we keep its license notice.
