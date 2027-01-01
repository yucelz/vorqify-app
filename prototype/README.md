# Test router

A prototype that tests one idea: can an answer continue when a computer that holds part of the model disappears?

It splits a tiny model into 8 parts, runs 3 copies of each part on one computer, and puts a small router between them. The tests then close or freeze copies in the middle of an answer.

**For experiments only.** It has no security, so never use it on an open network. It will be replaced by a Rust version.

| File | What it does |
|---|---|
| `router.py` | Picks a path for each question, and recovers when a copy is lost |
| `test_router.py` | Quick tests with a stand-in engine, nothing to install |
| `cluster.py` | Starts and stops the real engine, 24 processes and the router |
| `failure_tests.py` | Tests with the real engine and a tiny model |
| `parts_test.py` | Downloads every part of a model by itself, and compares the answers |
| `join_test.py` | New computers join a running group with one command, crash, come back and leave |
| `owner_test.py` | An agent stops when the owner needs the computer, and shares when they leave |
| `gpu_check.sh` | Tests a small split model on this computer's NVIDIA card, with one command |
| `gpu_check.py` | The test that `gpu_check.sh` runs |

## Quick tests

You only need Python. We ran them with Python 3.13 on Linux, where they take about 15 seconds.

    cd prototype
    python3 test_router.py

## Tests with the real engine

These need Linux and about 2 GB of free memory. No GPU is used.

### 1. Build the engine

We use [Skippy](https://github.com/Mesh-LLM/skippy) 0.80.18 at commit `09b894b`. The older 0.80.0 passed the same tests. The router depends on Skippy's internal message format, so **other versions may not work**. You need Rust, a C++ compiler, clang, lld, cmake and ninja.

    git clone https://github.com/Mesh-LLM/skippy && cd skippy
    git checkout 09b894b3ee82dfd236dc42798e2bfb91afcb8054
    scripts/prepare-llama.sh
    LLAMA_STAGE_BACKEND=cpu SKIPPY_SPEECH_RECOGNITION=OFF scripts/build-llama.sh --build-only

    # the engine also needs the onnxruntime library, taken here from its Python package
    pip download onnxruntime==1.24.2 --no-deps --only-binary=:all: -d ort
    (cd ort && unzip -q *.whl && mkdir lib && cp onnxruntime/capi/libonnxruntime.so.1.24.2 lib/ \
      && cd lib && ln -s libonnxruntime.so.1.24.2 libonnxruntime.so.1 \
      && ln -s libonnxruntime.so.1.24.2 libonnxruntime.so)

    export LD_LIBRARY_PATH=$PWD/ort/lib
    ORT_LIB_PATH=$PWD/ort/lib ORT_PREFER_DYNAMIC_LINK=1 cargo build --release --locked -p skippy-cli
    export SKIPPY=$PWD/target/release/skippy

### 2. Get the model

SmolLM2 135M, Q4_K_M, 105 MB. We take it from the Docker Hub image `ai/smollm2`:

    H=ed5fa30c487b282ec156c29062f1222e5c20875a944ac98289dbd242e947f747
    T=$(curl -s "https://auth.docker.io/token?service=registry.docker.io&scope=repository:ai/smollm2:pull" \
      | python3 -c "import json,sys; print(json.load(sys.stdin)['token'])")
    curl -L -H "Authorization: Bearer $T" -o smol135.gguf \
      https://registry-1.docker.io/v2/ai/smollm2/blobs/sha256:$H
    echo "$H  smol135.gguf" | sha256sum -c

### 3. Run

    cd prototype
    python3 cluster.py plan /path/to/smol135.gguf
    python3 failure_tests.py recovery    # about 3 minutes
    python3 failure_tests.py length      # about 5 minutes

This tests the router in Python. To test the real one, build it first and name it. Every copy then gets its own router, and the user asks through a stand-in server:

    cargo build --release --bins --examples --manifest-path ../Cargo.toml
    export VORQIFY_AGENT=../target/release/vorqify-agent

    python3 parts_test.py /path/to/smol135.gguf   # less than 1 minute
    python3 join_test.py /path/to/smol135.gguf    # less than 1 minute

To try it by hand, run `python3 cluster.py up`. Each copy of the first part then answers on its own port, 9337 to 9339, at `/v1/completions`. Stop it with `python3 cluster.py down`.

The results are in [section 14 of the architecture](../docs/ARCHITECTURE.md#14-test-results-so-far).

## Test on your own NVIDIA card

You need Ubuntu 24.04 or newer, an NVIDIA card with about 5 GB of free memory, and about 5 GB of disk space. Close games first.

    cd prototype
    bash gpu_check.sh

It downloads the released engine and a 1.1 GB model, checks both files, and runs 3 parts with 2 copies each on the one card. It installs nothing. Everything stays in the `run` folder, including the results in `run/gpu_check.txt`. Lines that mention "the answer was cut off" are expected when the first part is closed, because the test asks another copy to continue.

## Known limits

- Everything runs on one computer, with a simulated and steady delay.
- The Python router is one central program. The one in Rust runs once for each computer.
- Saved data stays in memory until the question ends, and grows with the conversation.
- If the first part is lost, the whole conversation is read again and the wording can change. With the Python router, the connection to the user also breaks.
- Only temperature 0 was tested, so every answer should be repeatable.
