# Try the VS Code extension

Everything runs on your own computer: the website, vorqify-server, and a small model that answers through our router. It is free, and nothing goes online. You need Ubuntu 24.04, [VS Code](https://code.visualstudio.com), and the three projects next to each other, all on `dev`.

**1. Website and server.** In a terminal, in `vorqify-server`. Leave it open:

    sudo docker compose up --build

**2. The model.** In a second terminal, in `vorqify-app`. Leave it open too, and wait for *Ready*:

    bash tests/local/start.sh

The first time it downloads an engine and a 1.1 GB model, unless the GPU check already did. It uses the NVIDIA card if about 4.5 GB of its memory is free, and the processor otherwise.

**3. The extension.** In a third terminal, in `vorqify-app`:

    bash extension/install.sh

Then open VS Code, open a folder with some code, and click the vorqify icon on the left.

## What to try

1. Press **Log in** or **Register**. Emails arrive at <http://localhost:8025>. On the website, press **Open VS Code**. Your browser and VS Code each ask once if that is OK.
2. Open a code file, press **Explain this file**.
3. Select a function, and ask for a change. Look at the comparison, then press **Accept** or **Reject**.
4. On the website, *My account* shows the key that VS Code got. If you remove it there, VS Code is logged out the next time it starts.

## Good to know

- **The model is small and makes mistakes.** It shows that the whole way works, not how good vorqify's answers will be. Selecting a few lines first works much better than asking about a whole file.
- The model has 3 parts, each with its own engine and router, all on this computer. There are no spare copies here, so losing a part ends the answer. The [failure tests](../../prototype/README.md) cover that.
- The extension asks the model directly. Later, vorqify-server passes the questions on.
- If the model doesn't fit on the card, use the processor: `VORQIFY_GPU=0 bash tests/local/start.sh`
- To remove the extension: `code --uninstall-extension vorqify.vorqify`
