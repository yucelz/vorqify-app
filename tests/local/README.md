# Try the VS Code extension

Everything runs on your own computer: the website, vorqify-server, and a small model that answers through our router. Your questions go from VS Code to vorqify-server, which checks who asks, counts the question and passes it on. It is free, and nothing goes online. You need Ubuntu 24.04, [VS Code](https://code.visualstudio.com), and the three projects next to each other, all on `dev`.

**1. Website and server.** In a terminal, in `vorqify-server`. Leave it open:

    sudo docker compose up --build

**2. The model.** In a second terminal, in `vorqify-app`. Leave it open too, and wait for *Ready*:

    bash tests/local/start.sh

The first time it downloads an engine and a 1.1 GB model, unless the GPU check already did. It uses the NVIDIA card if about 4.5 GB of its memory is free, and the processor otherwise.

**3. The extension.** In a third terminal, in `vorqify-app`:

    bash extension/install.sh

**Did you try an earlier version?** Run all three steps again after `git pull`, because all three parts changed. If VS Code is open, press `Ctrl+Shift+P` and choose *Developer: Reload Window*.

Then open VS Code, open a folder with some code, and click the vorqify icon on the left.

## What to try

1. Press **Log in** or **Register**. Emails arrive at <http://localhost:8025>. On the website, press **Open VS Code**. Your browser and VS Code each ask once if that is OK.
2. Open a code file, press **Explain this file**.
3. Select a function, and ask for a change. Look at the comparison, then press **Accept** or **Reject**.
4. Look at *Free today* above the question box. It goes down by one for each question. **20 a day is only an example**, the real number is not chosen yet.
5. See what happens at the limit: stop step 1 with `Ctrl+C`, and start it with `sudo DAILY_QUESTIONS=3 docker compose up --build`. Questions that you already asked today count too.
6. On the website, *My account* shows the key that VS Code got. If you remove it there, VS Code is logged out at the next question.

## Good to know

- **The model is small and makes mistakes.** It shows that the whole way works, not how good vorqify's answers will be. Selecting a few lines first works much better than asking about a whole file.
- The model has 3 parts, each with its own engine and router, all on this computer. There are no spare copies here, so losing a part ends the answer. The [failure tests](../../prototype/README.md) cover that.
- vorqify-server gives every question to this one model. Choosing between members' computers comes later. The model does not learn who asks.
- If VS Code says that no model is running although step 2 says *Ready*, the computer's firewall may be in the way. Step 2 then shows a command that opens it for Docker only.
- If the model doesn't fit on the card, use the processor: `VORQIFY_GPU=0 bash tests/local/start.sh`
- To remove the extension: `code --uninstall-extension vorqify.vorqify`
