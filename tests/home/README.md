# Home test: Ubuntu and an Intel MacBook

One small model, split over two real computers. The first and the last part run on the Ubuntu computer, the middle one on the MacBook. It is free, needs no GPU, and takes about 30 minutes, mostly downloads.

You need both computers in the same Wi-Fi, and later a phone hotspot.

1. **Once, on the MacBook:** install [Docker Desktop for Mac with Intel chip](https://docs.docker.com/desktop/setup/install/mac-install/) and open it.
2. **On the Ubuntu computer**, in the project folder:

       bash tests/home/ubuntu.sh

3. **On the MacBook:** run the one command that the Ubuntu computer shows. It starts with `curl`.

After that, the Ubuntu computer tells you what to do. Twice you only change the Wi-Fi of the MacBook:

| Step | You do | We learn |
|---|---|---|
| 1 | Nothing | The speed over home Wi-Fi, and whether the engine runs on the MacBook |
| 2 | Turn off the MacBook's Wi-Fi during an answer | Whether the answer continues without it |
| 3 | Connect the MacBook to the phone hotspot | Whether the two computers find each other over the internet |

If the engine does not run on the MacBook, the test still checks the encrypted connection, at home and on the hotspot. The test itself uses less than 10 MB of phone data. Other programs on the MacBook can use more.

The results are also in `prototype/run/home_test.txt`. To see which computers answered each question, run `python3 tests/home/paths.py` on Ubuntu. To stop early, press Ctrl+C on both computers.

## Good to know

- To find each other over the internet, the two computers use the [free public relays](https://docs.iroh.computer/concepts/relays) of iroh, the connection library. The relays see the internet addresses and the size of the traffic, but not what is in it. The real app will use our own.
- The MacBook gets its files over your home network, without encryption. They hold a key that only this test accepts. Do this in your own Wi-Fi, not in a public one.
- If the MacBook cannot load the files, a firewall on the Ubuntu computer may be on. This allows your home network in: `sudo ufw allow from 192.168.0.0/16`. To undo it: `sudo ufw delete allow from 192.168.0.0/16`.
- If Ubuntu says that Rust is too old, run `rustup update` and start again.
- To remove everything from the MacBook: `rm -rf ~/vorqify-home-test; docker image rm ubuntu:24.04`
