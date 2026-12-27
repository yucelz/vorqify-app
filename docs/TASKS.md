# Tasks

Last updated: 27 December 2026. The details of each step are in the [architecture](ARCHITECTURE.md), section 12.

**Now:** the first test version of the VS Code extension works, also on yucelz's Ubuntu computer: register or log in on the website, ask about a file, accept or reject the change. Questions now go through vorqify-server, which counts them for a daily limit. A small model answers through our router. *Share my GPU* works on Linux: vorqify-server gives the computer one part of the model, and sharing continues after VS Code closes. It is not tested with a real card yet (G8).

**Next:** the real server and *Share my GPU* are being connected (H1, G1). yucelz can try the agent on the NVIDIA card again (E4), now also locked away from personal files. Windows checks wait until the extension works on Ubuntu.

| Order | Blocker | Task | Row | Where | Time / cost (estimate) | Done when | Status |
|---|---|---|---|---|---|---|---|
| 1 | None | Test router in Python, with a first architecture document | A1 | `prototype/`, `docs/` | Free | Answers continue after a copy is lost | ✅ Done, PR 1 |
| 2 | A1 | 80B model split over 3 rented GPUs | A2 | `prototype/gpu-test/` | $2.77 (real cost) | 7 tokens a second for one question, and 3 times more in total with many | ✅ Done, PR 2 |
| 3 | A2 | Full architecture, with one install through VS Code | A3 | `docs/ARCHITECTURE.md` | Free | Version 1.15 is on `dev` | ✅ Done |
| 4 | None | **yucelz:** read the architecture, then ask for changes or say "start" | A4 | `docs/ARCHITECTURE.md` | Free | yucelz says "start" | ✅ Done for step 1, yucelz said it looks OK |
| 5 | None | Clickable screens with made-up data: side panel, sharing view and tray icon | A5 | `prototype/screens/` | 1 to 2 hours, free | Every screen can be clicked through in a browser | ✅ Done, sixth version after yucelz's comments |
| 6 | A5 | **yucelz:** try the screens, then ask for changes or approve them | A6 | `prototype/screens/` | About 15 minutes, free | yucelz says the screens are right | ✅ Done |
| 7 | A6 | Mock-up of the public dashboard: live GPU power and how it is used, the model being built with its progress and test scores, the roadmap, and a member's own part. With a drawing of the small meter for the VS Code panel | A7 | Moved to `vorqify-website` | 1 to 2 hours, free | yucelz can click through it with made-up data and says it is right | ✅ Done, yucelz likes it |
| 8 | A4 | Try the current engine with the test router on Ubuntu | B1 | `prototype/` | 1 to 2 hours, free | We know which engine version to use | ✅ Done, we use Skippy 0.80.18 |
| 9 | B1 | **yucelz:** run the engine test on the Ubuntu computer's GTX 1660 Ti, with `bash gpu_check.sh` | B5 | `prototype/gpu_check.sh` | About 10 minutes, free | A small split model answers on the GPU, and survives losing a part | ✅ Done, every answer finished |
| 10 | A4 | Check that a program keeps running after VS Code closes | B3 | `prototype/` | About 1 hour, free | It works on Ubuntu. Windows is checked in G3 | ✅ Done with the real extension on Linux: sharing continued after VS Code closed. yucelz checks it again in G8 |
| 11 | B1 | Prepare a model in separate parts | B4 | `crates/model/` | 1 to 2 hours, free with the tiny model | A computer downloads only its own part | ✅ Done, same answers as with the whole model. Not tried on the 80B yet |
| 12 | B1 | Path choice in Rust | C1 | `crates/router/` | About 1 hour, free | It finds the best path in every simulated group | ✅ Done, right in 3,000 of 3,000 groups |
| 13 | C1 | Recovery in Rust | C2 | `crates/router/`, `crates/engine/`, `crates/agent/` | 2 to 4 hours, free | It passes all the Python router's tests, and thousands of simulated losses. If the first part leaves, the user sees no error | ✅ Done, every answer right after more than 80,000 simulated losses |
| 14 | C2 | Move the saved data of running questions from memory to encrypted files | C3 | `crates/router/`, `crates/agent/` | 1 to 2 hours, free | Long conversations use little memory, and a left-over file cannot be read | ✅ Done, 262 MB of data needs 10 MB of memory |
| 15 | D1 | **yucelz:** try the engine on the Intel MacBook, on its processor, with Docker. Part of the home test (D3) | C4 | `tests/home/` | Included in D3 | A tiny model answers on the Mac, or we know that the Mac runs only the router | ✅ Done, it answers in Docker |
| 16 | C2 | Encrypted connections and computer keys | D1 | `crates/network/` | 2 to 3 hours, free | Two routers connect, and a stranger is refused | ✅ Done, all failure tests pass with encrypted connections |
| 17 | D1 | Signed member list, with a stand-in server | D2 | `crates/network/`, `tests/` | 1 to 2 hours, free | A removed member is refused within 10 minutes | ✅ Done, cut off after 0.2 seconds in the test |
| 18 | D1 | **yucelz:** home test between the Ubuntu computer and the MacBook, first in one Wi-Fi, then with the MacBook on a phone hotspot. One command on each | D3 | `tests/home/` | About 30 minutes, free | A tiny model answers across both, and continues when the MacBook leaves | ✅ Done, 1.0 s pause when the MacBook left |
| 19 | B4, D2 | Agent: checks with the memory minimum and speed test, download, start and stop the engine | E1 | `crates/agent/` | 2 to 4 hours, free | A new computer joins with one command on Ubuntu | ✅ Done on the processor. The real card is E4 |
| 20 | E1 | Pause, and the two sharing choices (when away, or always) | E2 | `crates/agent/` | 1 to 3 hours, free | The GPU memory is free within 2 seconds of *Stop*, or of the owner coming back | ✅ Done with a stand-in desktop and a made-up card. For a game it is 2 to 3 seconds |
| 21 | E1 | Lock the sharing program away from personal files, first on Ubuntu with the GPU | E3 | `crates/agent/` | 2 to 4 hours, free if a member's NVIDIA card is available | The engine answers on the GPU, and opening a personal file is refused | ✅ Done on the processor: files, other programs and connections are refused. The card itself works inside the lock too (GTX 1660 Ti). The engine on it is E4 |
| 22 | E1 | **yucelz:** approve the exact price of the 6 GPU test | F1 | Project chat | Price comes first | yucelz says yes to the price | 🟢 Ready to start |
| 23 | F1 | 80B on 6 rented GPUs, two copies of each part | F2 | Rented computers | About 4 hours, $5 to $15 | Answers continue after losing any part except the first, with a pause under 10 seconds at 1,500 tokens. We can set the speed minimum | ⛔ Blocked |
| 24 | A6, B3, E2 | *Share my GPU* in the VS Code extension, and the tray icon | G1 | `extension/`, `crates/tray/` | 2 to 4 hours, free | One install works on Ubuntu, including update and uninstall | 🔄 In progress: the button, pause, stop, when to share, an update while sharing is on, stopping after 7 days without VS Code, and cleaning up after uninstalling work on Linux, tested without a real card. The tray icon is missing |
| 25 | G1 | Try the split engine on GitHub's Windows, without a GPU | B2 | `.github/workflows/` | 1 to 3 hours, inside GitHub's free amount | A tiny model in 8 parts answers on Windows | ⛔ Blocked |
| 26 | A4, A6 | Code chat in the VS Code extension: ask, see the change, accept or reject | G4 | `extension/` | Free | A question about a real file gives a change that can be accepted | ✅ Done in a test version. A small model on this computer answers |
| 27 | G4 | **yucelz:** try the extension on the Ubuntu computer: log in, ask, accept a change | G5 | `tests/local/` | About 20 minutes, free | yucelz says it is right, or what to change | ✅ Tried on 27 December: login, questions and an accepted change worked. No comments yet on speed or the screens |
| 28 | G5 | Send the extension's questions through vorqify-server, and show the free questions left today. The same task as S13 in `vorqify-server` | G6 | `extension/`, `tests/local/` | Free | A question is answered through the server, and the daily limit stops one too many | ✅ Done, on one computer. 20 a day is an example |
| 29 | G6 | **yucelz:** try it on the Ubuntu computer | G7 | `tests/local/README.md` | About 10 minutes, free | yucelz says it is right, or what to change | ✅ Tried on 27 December: three questions answered and counted. The comparison was missing for files that were never saved, now fixed |
| 30 | G1 | Find a real Windows computer with an NVIDIA card | G2 | A first member, or rented | Free, or a price to approve | We can use one for a few hours | ⛔ Blocked |
| 31 | B2, E3, G2, G4 | Test everything on that Windows computer | G3 | Real Windows computer | 2 to 4 hours | One install works, and the GPU is freed when a game starts. We know if it can be locked away from personal files | ⛔ Blocked |
| 32 | A4 | Website with *Register*, *Log in* and the way back to VS Code | W1 | `vorqify-website`, rows W5, W7 and W8 there | Free | A new member registers and returns to VS Code, logged in | ✅ Done, on your own computer |
| 33 | E3, F2, G1, G4, W1 | Connect members' computers to the real server. Login and questions already work (G6) | H1 | `vorqify-server` row S9, `crates/agent/` | Not estimated | Members register or log in on the website, return to VS Code, and get work from it | 🔄 In progress: works on one computer, with questions, parts and the list of members from vorqify-server. Missing: an online server, and computers in different homes |
| 34 | None | **yucelz:** have a lawyer write or check the user agreement and the privacy notice | H3 | Outside the project | Price comes from the lawyer | Both texts are ready to accept | 🟢 Ready to start |
| 35 | C3, H1, H3 | First members | H2 | Members' homes | 2 weeks | About 10 members run it for two weeks | ⛔ Blocked |
| 36 | F2 | Later: test a Mixture of Experts (MoE) model that is bigger than 80B | F3 | Rented computers | Price comes first, not approved | We know its speed, the memory for each part, and how many computers it needs | ⛔ Blocked |
| 37 | E1 | **yucelz:** let a new computer join on the NVIDIA card: `bash tests/join/ubuntu.sh` | E4 | [tests/join](../tests/join/README.md) | About 15 minutes, free | It says *All good.* | 👤 Waiting for yucelz. *All good* once, but the engine did not use the card, because of the lock (E3). That is fixed, and `tests/join/card.sh` says that the card works inside the lock. Left: see the engine write at full speed on the card, with this test or *Share my GPU* |
| 38 | E2 | Slow down when the owner needs the internet, leave politely before an update, notice a hot card | E5 | `crates/agent/` | 1 to 3 hours, free | A video call is not disturbed while sharing | 🔄 In progress: built, and tested on Linux with a made-up call. Left: a real video call while the card answers questions |
| 39 | None | **yucelz:** share the NVIDIA card from VS Code, steps 7 to 13 | G8 | [tests/local](../tests/local/README.md) | About 20 minutes, free | The card answers, and yucelz says it is right, or what to change | 👤 Waiting for yucelz. First try on 2026-12-27: the card got ready, but then sharing hung in Loading and Stopping. Fixed the same day |

## How to read it

- **Order:** what comes first. Tasks whose blockers are done can also run at the same time.
- **Blocker:** the rows that must be done before this one.
- **Row:** a short name for the task. The letter is the group and the number is the task.
- **Time:** Claude's working time, as a rough estimate. It does not include waiting for an answer, or problems we do not know yet. Tests with members take real time.
- **Status:** ✅ Done, 🔄 In progress, 🟢 Ready to start, 👤 Waiting for yucelz, ⛔ Blocked.

**Nothing that costs money starts without yucelz's yes.**
