# Security check of the program on members' computers

28 December 2026, for version 0.1.0 on Linux. It covers the sharing program (`crates/`), the engine that it starts, and the VS Code extension (`extension/`).

**Who checked it:** we did, with Claude and with free tools from others. No outside company has checked it yet. A check like this finds known mistakes and mistakes that we thought of. It cannot prove that there are no others.

## Result

- We know no serious open problem. The tools found no known weakness that an attacker could use in what members receive, as far as we can tell.
- We found six gaps in our own lock around the engine and fixed them. None of them let the engine open personal files. The most important one: a harmful engine could have reached the internet.
- Some points stay open. They are at the end, and none of them is hidden from members.

## What the program can and cannot do on a member's computer

On Linux, the system itself enforces this. Ubuntu 24.04 has everything it needs.

| | The engine (runs the model) | Our sharing program (talks to the other computers) |
|---|---|---|
| Open personal files | No | No |
| Read the memory of other programs, or their passwords | No | No |
| Change files outside vorqify's folder | No | No |
| Internet | No. Only our own program on the same computer | Yes, that is its job |
| Your passwords and keys in the environment | Not passed on | It can see those that VS Code has, and does nothing with them |
| Your key ring, the desktop, other programs' connections | No | It asks the desktop whether you are away, and shows the icon. The system does not limit what it may ask |
| Computer's secret key | No | Yes, its own one |

Both can see the settings and programs of the system (`/etc`, `/usr`, `/opt`), and which programs run. The program shows whether the lock works on this computer. **On Mac, on Windows and on old versions of Linux there is no such lock yet.** There we must not say that vorqify *cannot* open your files.

The extension runs inside VS Code, so like every extension it could open what VS Code can open. It sends only the question, the earlier questions in the same chat, and the open file if you leave that switched on. It leaves out files that are made for secrets, and stops questions in which it sees a password or key. It does not find all of them.

## The tools

| Tool | Checks | Result |
|---|---|---|
| [cargo-audit](https://rustsec.org) 0.23.0 | 480 Rust packages against the RustSec list | 0 known vulnerabilities, 11 warnings in 3 packages, see below |
| [OSV-Scanner](https://google.github.io/osv-scanner/) 2.8.1, by Google | The same packages and 187 npm packages | The same warnings, and 2 medium ones in a tool that packs the extension. Members do not get that tool |
| [Trivy](https://trivy.dev) 0.77.0, by Aqua Security | Packages, passwords in files, settings | Nothing in the packages, no passwords. The relay ran as administrator in its container: changed. It has no health check: open. The relay does not run on members' computers |
| [Semgrep](https://semgrep.dev) 1.190.0, with its public rules | Our own code, 63 files | 20 hints. We looked at each one, and none is a mistake |
| [Gitleaks](https://gitleaks.io) 8.30.1 | Passwords and keys in all 77 earlier versions of the code | None. The one hit is a made-up password in a test |
| `npm audit` | What the extension takes along from others | 0 |

**The 11 warnings:**

- `heapless` 0.7.17 (9): mistakes in parts that nothing here uses. It comes with `postcard`, whose code uses only its simple lists and texts, and those have no warning. We cannot take the repaired version until `postcard` does.
- `atomic-polyfill` and `chrono` (2): nobody takes care of them any more. No weakness is known. Neither is part of the program on Linux.

Please name the tools as "checked with", never "approved by": their makers have not looked at vorqify.

## What we tried ourselves

We wrote a program that behaves like a harmful engine, and ran it inside the lock as a normal user, with 44 tries: open files directly and through links, look into other programs, use the internet in different ways, reach the desktop, and get more rights. We also asked the real engine questions the way a website would.

| Found | Fixed |
|---|---|
| One rare kind of internet connection (multipath TCP) passed the lock, so a harmful engine could have sent data out | The engine can open only plain TCP connections, and only to our program |
| Connections to virtual machines, and other rare kinds, were open | Refused |
| The engine got all settings of the environment, where people keep passwords for other services | It gets only what it needs |
| The engine could ask for the owner's key ring, and make rooms inside the system in which it has more rights | Refused |
| The engine could read memory that other programs share (`/dev/shm`) | Refused. NVIDIA's library works without it, tried on a GTX 1660 Ti |
| After a download, the first start of the engine had only the bigger lock of our program | It runs inside the small lock from the first second |

These tries are now part of our tests (`crates/agent/tests/lock.rs`), so the gaps cannot come back unnoticed. `join_test.py` with the real engine passed inside the new lock, on the processor. On a real card (GTX 1660 Ti), `tests/join/card.sh` says that NVIDIA's library works inside it. The engine itself on a card in the new lock is still to be seen (task E4).

**Read in the code, and found right:** downloads need the signature of the maker, orders need the signature of our server, connections to other computers are encrypted and strangers are refused, the secret key is readable only for its owner, answers cannot bring their own HTML, links or images into VS Code, and a change to a file waits for *Accept*. The engine writes no questions into its log.

## Open points

1. **Members can see parts of the work.** The computer with the first part of the model gets the question in readable form. Computers that work together also see each other's internet address, although vorqify never shows it. So: no passwords or secret code in questions.
2. **The engine answers on this computer without a password,** on a port that changes with every start. Another program on the same computer could use it to ask the model. It shows no questions of others, and it does not allow websites to read answers. A website with a special trick against browsers (DNS rebinding) could still ask it something.
3. **One rare kind of local connection** must stay open for NVIDIA's library. The engine could use it to talk to a program that listens in the same way. The desktop does not.
4. **The engine can wait for connections on a random port.** From outside, a home router normally blocks that.
5. **The engine is large C++ code** that we did not write, and we did not check it. The lock is there because of that.
6. **A server that somebody has taken over** could make members' computers ask for a web address in their own network. It would not get the answer.
7. **Not checked:** Windows, Mac, the website and the server. The small agent that repairs code gets its own check (task H6).
8. **Later:** an outside company (task H5), and a check of the finished file by virus scanners. This project is public since 1 January 2027, so both are possible now.

## Do it again

Before each release, from the main folder:

```bash
cargo audit
osv-scanner scan source -r .
trivy fs --scanners vuln,secret,misconfig --skip-dirs target .
semgrep scan --metrics=off --config p/rust --config p/typescript crates extension/src extension/panel
gitleaks git .
cargo test --release -p vorqify-agent
```
