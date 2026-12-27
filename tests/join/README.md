# A new computer joins with one command

This tests the agent, the program that shares a member's GPU, on your own Ubuntu computer with an NVIDIA card. It is free, and nothing leaves your computer. You need Ubuntu 24.04 or newer and about 6 GB of free memory. Close games first, and stop [tests/local](../local/README.md) if it is running, because both use the same ports. If another program uses one of them, the test says which.

    bash tests/join/ubuntu.sh

It starts a small group that runs a model in 3 parts on the processor. Then three new computers join, each played by one agent. The first one uses your card. The test checks that:

1. each new computer tests its speed, downloads the engine and only its own part, and joins, locked away from your personal files
2. a card with too little memory gets nothing to do
3. the new computers take over in the middle of an answer
4. a crashed engine starts again, and a crashed agent leaves nothing running on the card
5. the memory of the card is free within 2 seconds after *Stop*

At the end it says **All good.** If not, please send me the output. The downloads (about 2 GB, less if you ran the other tests) stay in `prototype/run/`, which you can delete.

## Only the card and the lock

    bash tests/join/card.sh

This takes seconds. It should say *it works* twice: without the lock that keeps vorqify away from your files, and inside it.

## By hand

    vorqify-agent share --server URL --server-key KEY --maker-key KEY
    vorqify-agent status
    vorqify-agent pause      # also: resume, idle, always
    vorqify-agent stop

Members will never type this. The VS Code extension starts and stops the agent.
