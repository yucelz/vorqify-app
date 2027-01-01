# Our own relay

Computers at home are hidden behind a router. They meet at a relay, which tells each one its public address. Most of them then find a direct way to each other. The others go on through the relay. It sees only encrypted data.

We use the ready program [iroh-relay](https://github.com/n0-computer/iroh), unchanged. [relay.toml](relay.toml) holds our settings:

- **Only our members:** the relay asks vorqify-server about each computer before it lets it in.
- **A speed limit** for each computer: 1 MB a second, a first guess.

## What it needs

One small server with a public address, a name like `relay.example.com`, and these open ports:

| Port | For |
|---|---|
| 443 TCP | Everything, also for networks that let no UDP through |
| 7842 UDP | Tells computers their public address. Without it, nobody finds a direct way |
| 80 TCP | A check that there is internet |

Members open no ports. Their computers use any free one.

## Start it

1. Put the two names and an email address for the certificate into a copy of `relay.toml`.
2. Build it: `docker build -t vorqify-relay relay`
3. Start it: `docker run -d --restart unless-stopped --network host -v relay:/var/lib/relay -v ./relay.toml:/etc/relay.toml:ro vorqify-relay`
4. Set `RELAYS=https://relay.example.com` in vorqify-server. With other ports: `RELAYS=https://relay.example.com:8443?udp=9000`

**Run two, in different places.** Name both in `RELAYS`, with a comma between them. Members then use the nearer one. If it ends, those who need a relay are connected through the other one after about 2.5 seconds. With only one relay, they stop answering until it is back.

Two relays in different places are better than one: if one ends, computers without a direct way still reach each other. Write both into `RELAYS`, with a comma between them.

`tests/rented/relay_server.py` tests the relay with made-up homes, or with rented computers.
