# vorqify for VS Code (Beta)

Ask for code, see the change next to your own, and accept or reject it. Or let vorqify repair your code until its tests pass.

**This is a beta version.** Things can go wrong, and the model makes mistakes. Read each change before you accept it.

## Start

1. Click the vorqify icon on the left side of VS Code.
2. Press **Register**, or **Log in** if you have an account. The website opens in your browser.
3. Open the link in the email that you get, then press **Open VS Code** on the website. If VS Code does not open, copy the code from the page into the vorqify panel.

## What you can do

- **Ask about your code.** Open a file, or select some lines, and ask. To change only one part, select it first.
- **Add other files with @.** Type `@` in your question and choose a file or a folder, for example: *Use `@prices.py` and add an export to `@report.py`*. One answer can change several of these files, and you accept or reject each change.
- **Fix my code until the tests pass.** vorqify runs your project's tests, suggests a repair, and runs them again after you accept it, up to 5 times. Python and TypeScript are tested best.
- **Report a problem.** You see everything before it is sent. We answer under *My account* on the website.

You have a number of free questions each day. The panel shows how many are left. Each try of a repair is one question.

**Coming soon:** share your graphics card, and help build our own coding model.

Tested on Linux and on a Mac. We have not tested it on Windows yet.

## What it sends

- Your question, the last two questions with their answers, the file shown in the question box, and the files and folders that you name with `@`. Press × to leave the open file out. After the answer, *More details* lists what was sent.
- All of this goes to our server, which passes it on without your name to an outside company and the company that runs the model for it. We keep only the number of questions you asked, not their text.
- *Fix my code until the tests pass* also sends the output of your tests, the test file and up to three files that they use.
- Questions and files that look like they contain a password or key are not sent. This check can't find everything, so **don't use it with secret code.**

## What it runs and changes

- It changes a file only after you press **Accept**.
- The chat never runs code. *Fix my code until the tests pass* runs the command that you allow, on your computer. After **Accept and run the tests** that includes the model's change.
