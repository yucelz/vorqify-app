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

## Again, with our own relay

The first test, on 27 December 2026, used the free public relays. This one asks if our own relay does the same job (task D4). It takes about 15 minutes, needs less than 10 MB of phone data, and **costs money, up to about $0.25, so it needs yucelz's yes**.

1. Claude rents a small machine for the relay (`python3 tests/rented/rent.py relay home`). After about 6 minutes, `rent.py relay home-command` shows a command. The machine deletes itself after 1.25 hours.
2. **On the Ubuntu computer**, run that command. It is long, because it holds the certificate of the relay:

       bash tests/home/ubuntu.sh 'https://…' LS0t…

3. **On the MacBook**, in the same Wi-Fi: open Docker Desktop, and run the `curl` command that Ubuntu shows.
4. When Ubuntu asks for it, connect the MacBook to the phone's hotspot, and press Enter on Ubuntu.

The goal is *Phone hotspot: connected directly*.

## Good to know

- To find each other over the internet, the two computers use the [free public relays](https://docs.iroh.computer/concepts/relays) of iroh, the connection library. The relays see the internet addresses and the size of the traffic, but not what is in it. The real app will use our own.
- The MacBook gets its files over your home network, without encryption. They hold a key that only this test accepts. Do this in your own Wi-Fi, not in a public one.
- If the MacBook cannot load the files, a firewall on the Ubuntu computer may be on. This allows your home network in: `sudo ufw allow from 192.168.0.0/16`. To undo it: `sudo ufw delete allow from 192.168.0.0/16`.
- If Ubuntu says that Rust is too old, run `rustup update` and start again.
- To remove everything from the MacBook: `rm -rf ~/vorqify-home-test; docker image rm ubuntu:24.04`
