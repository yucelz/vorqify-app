# vorqify-app

Share your GPU and run big AI models together.

vorqify-app will let many computers run an AI model that is too big for one of them. Each computer holds a part of the model, and several computers hold a copy of the same part, so answers keep going when someone leaves.

**Status: early development.** The router works in tests on one computer, with encrypted connections. A tiny model also answered across two real computers. A first test version of the VS Code extension works on one computer. There is no usable release yet.

- [Architecture](docs/ARCHITECTURE.md): the full design, what we measured, what is still unproven, and the order of building.
- [Tasks](docs/TASKS.md): what is done, what is next, and what blocks it.
- [Clickable screens](prototype/screens/README.md): what members will see in VS Code, with made-up data.
- [Website](https://github.com/yucelz/vorqify-website/tree/dev): the main page with the public dashboard, in its own project.
- [VS Code extension](extension/README.md): log in, ask for code, and accept or reject the change. [How to try it](tests/local/README.md).
- [Router](crates/router/src/lib.rs): chooses the computers for each question, and replaces those that leave. In Rust.
- [Model parts](crates/model/src/lib.rs): downloads only the part of a model that a computer needs. In Rust.
- [Agent](tests/join/README.md): lets a new computer join a group with one command. In Rust.
- [Test router](prototype/README.md): the first version in Python, and the tests with the real engine.
- [Home test](tests/home/README.md): one model over two real computers.
- [80B test](prototype/gpu-test/README.md): an 80B model running across three countries, with speeds and limits.

## Build and test

You need [Rust](https://rustup.rs) 1.91 or newer.

    cargo build --release
    cargo test --release

The tests simulate 2,000 groups that keep losing computers, in about 10 seconds. For more, set `VORQIFY_SIMULATIONS=100000`. The tests with the real engine are in [prototype/](prototype/README.md).

The extension needs Node.js 22.18 or newer. In `extension/`: `npm ci`, `npm run check`, `npm test`, and `npm run package`.

Routers accept only encrypted connections, and only from computers in their group. The server signs the list of members, and a list is valid for 10 minutes at most.

License: [Apache 2.0](LICENSE)
