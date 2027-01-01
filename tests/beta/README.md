# Try version 0.1

The same steps for yucelz and for every beta tester. You need [VS Code](https://code.visualstudio.com), and Python 3 for step 5.

1. **Install:** register on the website first and download `vorqify-beta.vsix` in *My account*, or use a file that you made yourself. Open VS Code, press `Ctrl+Shift+P` (on a Mac `Cmd+Shift+P`), choose *Extensions: Install from VSIX*, and select `vorqify-beta.vsix`.
2. **Register,** if you have no account yet: click the vorqify icon on the left side and press **Register**. The website asks for the name and password of the preview, which yucelz gives you. Open the link in the email.
3. **Log in:** press **Log in** in the vorqify panel, log in on the website, and press **Open VS Code**. If VS Code does not open, copy the code from the page into the vorqify panel, under *I have a code*.
4. **Ask:** open a file with code, and press **Explain this file**. To add other files, type `@` in your question and choose a file or a folder.
5. **Repair:** open the folder of a project with failing tests, such as [example](../local/example), and press **Fix my code until the tests pass**. Look at each change before you accept it.
6. **Report:** press **Report a problem**, look at what would be sent, and send it.

**Did you try an earlier version on this computer?** Open the VS Code settings, search for *vorqify*, and reset both addresses.

To make the file: `bash extension/install.sh --beta`. To install a newer one, repeat step 1.
