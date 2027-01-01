#!/bin/bash
# Can the relay of the last home test tell this computer its public address? Without that,
# there is no direct way between two homes. Takes 10 seconds, and shows no address.
cd "$(dirname "$0")/../.."
AGENT=$PWD/target/release/vorqify-agent RUN=$PWD/prototype/run
FOLDER=$(mktemp -d)
trap 'rm -r "$FOLDER"' EXIT
KEYS=("$("$AGENT" key "$FOLDER/0" | grep -oE '[0-9a-f]{64}')" "$("$AGENT" key "$FOLDER/1" | grep -oE '[0-9a-f]{64}')")
python3 - "$RUN/group.json" "$FOLDER" "${KEYS[@]}" <<'PYTHON'
import json, sys
old, folder, *keys = sys.argv[1:]
members = [dict(id=str(n + 1), part=n, key=key, addresses=[]) for n, key in enumerate(keys)]
relays = json.load(open(old))["relays"]
json.dump(dict(members=members, places=1, relays=relays), open(f"{folder}/group.json", "w"))
json.dump(dict(member="1", key=f"{folder}/0", saved_data=f"{folder}/saved", engine="127.0.0.1:9",
               engine_out="127.0.0.1:0"), open(f"{folder}/config.json", "w"))
PYTHON
VORQIFY_LOG=iroh=debug SSL_CERT_FILE=$RUN/relay.pem timeout 10 "$AGENT" router \
  --group "$FOLDER/group.json" --config "$FOLDER/config.json" > "$FOLDER/log" 2>&1
has() { grep -qE "$1" "$FOLDER/log" && echo yes || echo no; }
echo "The program ran:                      $(has 'net_report starting')"
echo "The relay answers over HTTPS:         $(has 'relay::connected')"
echo "The relay tells the public address:   $(has 'QadProbeReport')"
grep -E "^Error|^ +[0-9]:|QAD.*(fail|error|timed)" "$FOLDER/log" | sed -E 's/([0-9]{1,3}\.){3}[0-9]{1,3}/(address)/g' | cut -c1-200 | head -5
exit 0
