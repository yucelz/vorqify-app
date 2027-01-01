# Clickable screens

A throwaway prototype of what members see: the vorqify panel in VS Code, the sharing view and the tray icon. **All data is made up.** There is no engine, server or real sign-in behind it, and the credit amounts are examples.

**To try it:** open `index.html` in any browser. It is one file and needs no installation.

## What to try

1. Press **Register** or **Log in**. Both open a made-up vorqify website in a browser window, and bring you back to VS Code. The user agreement and privacy notice open in pop-ups. **Their text is only a placeholder.** vorqify then asks once whether you want to share your GPU. Press **Share my GPU**, or **Not now**.
2. Write code in the editor as usual. Ask one of the sample questions in the box at the bottom left, then accept or reject the change in the editor.
3. Under **Event**, choose **You leave the computer** to see sharing start, and **You come back** to see it stop.
4. Close VS Code with the × and use the vorqify icon near the clock.

The white bar at the top belongs to the prototype, not to the product:

| Control | What it does |
|---|---|
| **Go to** | Jumps to a screen, such as a change to review, a pause or a problem |
| **Computer** | Shows Ubuntu, Windows, a card that is too small, a slow card, or a Mac that cannot share |
| **Event** | Starts a game, stops the internet, restarts the computer, makes vorqify busy, and more |

The yellow labels explain the screen. They also belong to the prototype, and **Hide labels** removes them.

## What it does not decide

- The website's address and design. `www.example.com` is a placeholder.
- The chat is drawn as our own panel. The real extension could use VS Code's built-in chat instead.
- Waiting times are shortened. For example, the download takes seconds.
- The screens follow sections 6 and 8 of the [architecture](../../docs/ARCHITECTURE.md). If they differ, the architecture is right until yucelz decides otherwise.
