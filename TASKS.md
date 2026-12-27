# Tasks

Last updated: 27 December 2026. The details of each step are in the [architecture](docs/ARCHITECTURE.md), section 12.

**Next:** yucelz reads the architecture (A4). After that, coding can start with B1.

| Order | Blocker | Task | Row | Where | Time / cost (estimate) | Done when | Status |
|---|---|---|---|---|---|---|---|
| 1 | None | Test router in Python, with a first architecture document | A1 | `prototype/`, `docs/` | Free | Answers continue after a copy is lost | ✅ Done, PR 1 |
| 2 | A1 | 80B model split over 3 rented GPUs | A2 | `prototype/gpu-test/` | $2.77 (real cost) | 7 tokens a second for one question, and 3 times more in total with many | ✅ Done, PR 2 |
| 3 | A2 | Full architecture, with one install through VS Code | A3 | `docs/ARCHITECTURE.md` | Free | Version 1.1 is on `dev` | ✅ Done |
| 4 | None | **yucelz:** read the architecture, then ask for changes or say "start" | A4 | `docs/ARCHITECTURE.md` | Free | yucelz says "start" | 👤 Waiting for yucelz |
| 5 | A4 | Try the current engine with the test router on Ubuntu | B1 | `prototype/` | 1 to 2 hours, free | We know which engine version to use | ⛔ Blocked |
| 6 | B1 | Try the split engine on GitHub's Windows, without a GPU | B2 | `.github/workflows/` | 1 to 3 hours, inside GitHub's free amount | A tiny model in 8 parts answers on Windows | ⛔ Blocked |
| 7 | A4 | Check that a program keeps running after VS Code closes | B3 | `prototype/` | About 1 hour, free | It works on Windows and Ubuntu | ⛔ Blocked |
| 8 | B1 | Prepare a model in separate parts | B4 | `prototype/` | 1 to 2 hours, free with the tiny model | A computer downloads only its own part | ⛔ Blocked |
| 9 | B1 | Path choice in Rust | C1 | `crates/router/` | About 1 hour, free | It finds the best path in every simulated group | ⛔ Blocked |
| 10 | C1 | Recovery in Rust | C2 | `crates/router/`, `crates/engine/` | 2 to 4 hours, free | It passes all the Python router's tests, and thousands of simulated losses | ⛔ Blocked |
| 11 | C2 | Encrypted connections and computer keys | D1 | `crates/network/` | 2 to 3 hours, free | Two routers connect, and a stranger is refused | ⛔ Blocked |
| 12 | D1 | Signed member list, with a stand-in server | D2 | `crates/network/`, `tests/` | 1 to 2 hours, free | A removed member is refused within 10 minutes | ⛔ Blocked |
| 13 | D2 | **With yucelz:** test between the Ubuntu computer and the Mac | D3 | yucelz's two computers | About 1 hour together, free | A tiny model answers across both | ⛔ Blocked |
| 14 | B4, D2 | Agent: checks, download, start and stop the engine | E1 | `crates/agent/` | 2 to 4 hours, free | A new computer joins with one command, on Linux and Windows | ⛔ Blocked |
| 15 | E1 | Pause, hours, and power and data limits | E2 | `crates/agent/` | 1 to 3 hours, free | The GPU memory is free within 2 seconds of *Stop* | ⛔ Blocked |
| 16 | E1 | **yucelz:** approve the exact price of the 6 GPU test | F1 | Project chat | Price comes first | yucelz says yes to the price | ⛔ Blocked |
| 17 | F1 | 80B on 6 rented GPUs, two copies of each part | F2 | Rented computers | About 4 hours, $5 to $15 | Answers continue after losing any part except the first, with a pause under 10 seconds at 1,500 tokens | ⛔ Blocked |
| 18 | B3, E2 | *Share my GPU* in the VS Code extension, and the tray icon | G1 | `vorqify-vscode`, `crates/tray/` | 2 to 4 hours, free | One install works on Ubuntu, including update and uninstall | ⛔ Blocked |
| 19 | G1 | Find a real Windows computer with an NVIDIA card | G2 | A first member, or rented | Free, or a price to approve | We can use one for a few hours | ⛔ Blocked |
| 20 | B2, G2 | Test everything on that Windows computer | G3 | Real Windows computer | 2 to 4 hours | One install works, and the GPU is freed when a game starts | ⛔ Blocked |
| 21 | F2, G3 | Connect to the real server | H1 | `vorqify-server`, `crates/agent/` | Not estimated, the server is not started | Members sign in and get work from it | ⛔ Blocked |
| 22 | H1 | First invited members | H2 | Members' homes | 2 weeks | About 10 members run it for two weeks | ⛔ Blocked |

## How to read it

- **Order:** what comes first. Tasks whose blockers are done can also run at the same time.
- **Blocker:** the rows that must be done before this one.
- **Row:** a short name for the task. The letter is the group and the number is the task.
- **Time:** Claude's working time, as a rough estimate. It does not include waiting for an answer, or problems we do not know yet. Tests with members take real time.
- **Status:** ✅ Done, 🔄 In progress, 🟢 Ready to start, 👤 Waiting for yucelz, ⛔ Blocked.

**Nothing that costs money starts without yucelz's yes.**
