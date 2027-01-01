# vorqify-app

**A coding AI model that its community builds and runs together.**

This project holds the two programs that run on a member's computer: the vorqify extension for VS Code, and the program that shares a graphics card. The code is open, so everyone can see what they do.

More about vorqify: [vorqify.com](https://vorqify.com)

## Where we are (January 2027)

**vorqify is a beta.** Registration opens on 4 January 2027 at [vorqify.com](https://vorqify.com). Your account page there has the download for VS Code. vorqify is free, with a daily limit.

| Part | What it does | State |
|---|---|---|
| **Chat in VS Code** | Ask about your code, see the change next to your own, and accept or reject it | In version 0.1, works on Linux and Mac |
| **Fix my code until the tests pass** | Runs your tests, suggests a repair, and runs them again after you accept it, up to 5 times. Python and TypeScript are tested best | In version 0.1, works on Linux and Mac |
| **Share my GPU** | Your graphics card runs one part of a big model, together with the cards of others | Works in our tests on Linux with NVIDIA cards. Comes with version 0.2 |
| **Windows** | | Not tested yet |

**Who answers today:** an AI model that an outside company runs. Your question and the files you send with it go through our server to that company, without your name. The cards of our members take over step by step, once sharing opens.

## How sharing works

Many good models are too big for one graphics card. So each computer holds one part of the model, and several computers hold a copy of the same part. When someone leaves, a copy takes over and the answer goes on.

What we measured:

- **An 80B model on 6 rented cards:** we switched off a card while 6 answers were running, three times, for a different part each time. All 18 answers went on, after a pause of 4.6 to 7.9 seconds at most.
- **Two computers at home:** when one left during an answer of a small model, the other took over after 1.0 second.

The sharing program is off until you turn it on. On Linux it is locked away from your personal files. What we checked, and which points are still open, is in our own [security check](docs/SECURITY-CHECK.md). No outside company has checked it yet.

## Look around

- [VS Code extension](extension/README.md): what it can do, what it sends, and what it runs on your computer.
- [Architecture](docs/ARCHITECTURE.md): the full design, what we measured, and what is still unproven.
- [Tasks](docs/TASKS.md): what is done, and what is next.
- The sharing program, in Rust: the [agent](crates/agent/src/main.rs) runs on the member's computer, the [router](crates/router/src/lib.rs) chooses the computers for each question, and the [model parts](crates/model/src/lib.rs) are downloaded one by one.
- Tests with real computers: [at home](tests/home/README.md), [on rented cards](tests/rented/README.md), and [the first one with an 80B model](prototype/gpu-test/README.md).

The server with the accounts and the website are separate projects, and they are not public. So you can build and test this code, but the whole service does not run without them.

## Build and test

The sharing program needs [Rust](https://rustup.rs) 1.91 or newer:

    cargo build --release
    cargo test --release

The tests simulate 2,000 groups that keep losing computers. For more, set `VORQIFY_SIMULATIONS=100000`. The tests with the real engine are in [prototype/](prototype/README.md).

The extension needs Node.js 22.18 or newer:

    cd extension
    npm ci
    npm run check
    npm test
    npm run package

## License

[Apache 2.0](LICENSE)
