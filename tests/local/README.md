# Try the VS Code extension

Everything runs on your own computer: the website, vorqify-server, and a small model that answers through our router. You can also share your NVIDIA card with it. Your questions go from VS Code to vorqify-server, which checks who asks, counts the question and passes it on. It is free, and nothing goes online. You need Ubuntu 24.04, [VS Code](https://code.visualstudio.com), and the three projects next to each other, all on `dev` and with the newest changes (`git pull` in each).

**1. Website and server.** In a terminal, in `vorqify-server`. Leave it open:

    sudo docker compose up --build

**2. The model.** In a second terminal, in `vorqify-app`. Leave it open too, and wait for *Ready*:

    bash tests/local/start.sh

The first time it downloads a 1.1 GB model, and the engine for your NVIDIA card (1.8 GB), unless the GPU check or the [join test](../join/README.md) already did. It starts three test computers on your processor, each with one part of the model. Your card is not used yet.

**3. The extension.** In a third terminal, in `vorqify-app`:

    bash extension/install.sh

This also builds the sharing program that comes with the extension.

The extension uses the online server. For this test, open the VS Code settings, search for *vorqify*, and enter `http://localhost:4321` as website and `http://localhost:8080` as server. Afterwards, reset both.

**Did you try an earlier version?** Run all three steps again after `git pull`, because all three parts changed. If VS Code is open, press `Ctrl+Shift+P` and choose *Developer: Reload Window*.

Then open VS Code, open a folder with some code, and click the vorqify icon on the left.

## What to try

1. Press **Log in** or **Register**. Emails arrive at <http://localhost:8025>. On the website, press **Open VS Code**. Your browser and VS Code each ask once if that is OK.
2. Open a code file, press **Explain this file**.
3. Select a function, and ask for a change. Look at the comparison, then press **Accept** or **Reject**.
4. Look at *Free today* above the question box. It goes down by one for each question. **20 a day is only an example**, the real number is not chosen yet.
5. See what happens at the limit: stop step 1 with `Ctrl+C`, and start it with `sudo DAILY_QUESTIONS=3 docker compose up --build`. Questions that you already asked today count too.
6. On the website, *My account* shows the key that VS Code got. If you remove it there, VS Code is logged out at the next question.

## Let vorqify fix your code

vorqify runs your project's tests, suggests a repair, and runs them again, until they pass or after 5 tries. It is made for any language. We tested Python and TypeScript.

1. In VS Code, open the folder [example](example) from here, with *File, Open Folder*. It has two mistakes, and Python is enough to run it. If VS Code asks, trust the folder, because tests run the project's code. Your own project works too, if its tests run in a terminal.
2. Press **Fix my code until the tests pass**. vorqify shows the command, and you can change it. Press **Run the tests**.
3. Look at the repair next to your code, then press **Accept and run the tests** or **Reject**. The tests then run the changed code on your computer.
4. At the end, **Undo all changes** brings your files back.

Each try is one of your free questions. Running the tests is free. The small model can repair the example, but it often repeats itself, and it fails at harder mistakes. After two answers without a new repair, vorqify stops and saves your questions.

## Share your GPU

7. Click the vorqify icon and press **Share my GPU**. Your computer downloads one part of the model, 360 to 600 MB, and the engine if needed. Both come from this computer, so it is quick.
8. The normal choice is *When I'm not using my computer*, so it then says *Waiting until you’re away*. To see it work now, choose **Always**. It should say that your GPU is ready, and `nvidia-smi` should show `skippy`. If it says *Ready. Waiting for other members* for more than a minute, the test computers are not running: look at the terminal of step 2, or run `start.sh` again. An earlier one that still runs ends by itself.
9. Ask a question. Your card now works on every answer, because the test computer with the same part rests. The terminal of step 2 says so: *Your card holds part 2 now*, or another part.
    *Sharing* also counts it, under *Credits*, *More details*: *Your computers also worked on 1 answer for yourself*. Your own questions earn nothing. Answers for a second account earn credits, but here they stay *being checked*: a check needs another copy of each part, on another computer.
10. Press **Pause** or **Stop sharing** while an answer is running. The answer should wait a few seconds and then continue, and the memory of your card should be free again.
11. Close VS Code. `nvidia-smi` should still show `skippy`, and the vorqify icon should stay at the top right of the screen. Click it: the menu shows the state and has *Pause* and *Stop sharing*. Open VS Code again, and it should show the same state.
12. Go back to *When I'm not using my computer* and leave the computer alone for 5 minutes. It should start by itself, and stop when you touch the mouse.
13. On the website, *My account* now shows your computer. **Remove** takes it out of vorqify.

**When you finish,** press **Stop sharing**. Closing the terminals does not stop it.

## Good to know

- **The model is small and makes mistakes.** It shows that the whole way works, not how good vorqify's answers will be. Selecting a few lines first works much better than asking about a whole file.
- The model has 3 parts, each with its own engine and router, all on this computer. Only the part that your card holds has a spare copy. If you stop step 2, answers stop.
- vorqify-server tells each computer which part to hold, and gives each question to a computer with the first part. The computers do not learn who asks.
- If VS Code says that no model is running although step 2 says *Ready*, or step 2 never gets ready, the computer's firewall may be in the way. Step 2 then shows a command that opens it for Docker only.
- Sharing keeps everything in `~/.local/share/vorqify`. If something goes wrong, `agent.log` and `engine.log` there usually say why.
- To remove the extension: `code --uninstall-extension vorqify.vorqify`
