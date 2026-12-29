# vorqify for VS Code

Ask a coding model for help, see its change next to your code, and accept or reject it. Later, the model runs on GPUs that vorqify's members share.

**This is a test version.** What works and what doesn't:

| Works | Not yet |
|---|---|
| Register and log in through the vorqify website | A public server and website. Both run on your own computer |
| Ask about the open file or the selected lines | Answers from other members' computers. At first an outside company, OpenRouter, answers. In a local test, a small model on your own computer does, and it makes mistakes |
| Share your NVIDIA card on Linux: when you are away, or always. Pause and stop at any time | Credits, an icon near the clock, Windows, and the speed minimum |
| Review a change, then accept or reject it | |
| See how many free questions are left today | The real daily limit. 20 is an example |

## What it sends

- Your question, the last two questions with their answers, and the file shown under your question. Press × to leave the file out.
- All of this goes to vorqify-server, which passes it on without your name to an outside company, OpenRouter, and the company that runs the model for it. The server keeps only the number of questions you asked today.
- Questions and files that look like they contain a password or key are not sent. This check can't find everything.
- It changes a file only after you press **Accept**.
- *Fix my code until the tests pass* also sends the output of your tests, the test file and up to three files that they use. It runs the command that you allow, and after **Accept and run the tests** that includes the model's change. The chat never runs code.

## What sharing does

- **It is off until you press *Share my GPU*,** and it stops when you press *Stop sharing* or log out. It continues when you close VS Code. After a restart of the computer it starts again when you open VS Code. After an update, the new version takes over when VS Code opens, and keeps your pause.
- It runs one part of a model on your graphics card. It keeps everything in `~/.local/share/vorqify`, and doesn't open your personal files. On Ubuntu 24.04 the system also blocks it from opening them, and the panel says so.
- vorqify-server learns the name and free memory of the card, the free disk space, and the address of the computer. Other computers in the group learn the address too, because they work together directly. No screen shows it.
- **Removing the extension also ends sharing** and deletes that folder. VS Code does this when it starts again, sometimes only at the second or third start. To end sharing at once, press *Stop sharing* first.
- If VS Code with vorqify is not open for 7 days, sharing stops by itself. It goes on when you open VS Code again.

How to try it: [tests/local](https://github.com/yucelz/vorqify-app/blob/dev/tests/local/README.md).
