# vorqify for VS Code

Ask a coding model for help, see its change next to your code, and accept or reject it. Later, the model runs on GPUs that vorqify's members share.

**This is a test version.** What works and what doesn't:

| Works | Not yet |
|---|---|
| Register and log in through the vorqify website | A public server and website. Both run on your own computer |
| Ask about the open file or the selected lines | Answers from other members' computers. A small model on your own computer answers, and it makes mistakes |
| Review a change, then accept or reject it | Sharing your GPU, and credits |
| See how many free questions are left today | The real daily limit. 20 is an example |

## What it sends

- Your question, the last two questions with their answers, and the file shown under your question. Press × to leave the file out.
- All of this goes to vorqify-server, which passes it on to the model without your name. The server keeps only the number of questions you asked today.
- Questions and files that look like they contain a password or key are not sent. This check can't find everything.
- It never runs code that the model writes, and changes a file only after you press **Accept**.

How to try it: [tests/local](https://github.com/yucelz/vorqify-app/blob/dev/tests/local/README.md).
