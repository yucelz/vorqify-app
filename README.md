# vorqify-app

Share your GPU and run big AI models together.

vorqify-app will let many computers run an AI model that is too big for one of them. Each computer holds a part of the model, and several computers hold a copy of the same part, so answers keep going when someone leaves.

**Status: early design.** There is no usable release yet.

- [Architecture](docs/ARCHITECTURE.md): how it works, what we measured, and what is still unproven.
- [Test router](prototype/README.md): a Python prototype that shows answers surviving lost computers. The real router will be written in Rust.

License: [Apache 2.0](LICENSE)
