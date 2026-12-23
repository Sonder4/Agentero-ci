# Agentero self-hosted bridge relay

Mobile access needs a server both sides can reach. Agentero ships without one:
run this relay on your own server, then enter its address and access key in
**Settings → Mobile access** on each computer. Phones need no setup, the pairing
QR code carries the address.

The relay forwards encrypted frames by `serverId`. It never sees Vault or Agent
content.

The examples use `relay.example.com`. Replace it with your own name.

## Who can use it

- **Computers** (role `server`) send `Authorization: Bearer <access key>` on
  every connection. Without a valid key the upgrade is refused with HTTP 401.
- **Phones** (role `client`) send no key. They reach a computer only while that
  computer is connected, and it still has to accept their pairing.
- The relay refuses to start without an access key of at least 24 characters.
- `GET /healthz` answers `{"ok":true}` and nothing else.

## Install on Debian

Needs Node.js 20 or newer, Caddy, and a TLS certificate for the name.

```bash
useradd --system --home /opt/agentero-relay --shell /usr/sbin/nologin agentero-relay
install -d -m 755 /opt/agentero-relay
# copy relay.mjs, package.json and package-lock.json into /opt/agentero-relay
cd /opt/agentero-relay && npm ci --omit=dev

# the access key, readable by root only
install -d -m 755 /etc/agentero
(umask 077 && echo "RELAY_ACCESS_KEY=$(openssl rand -hex 32)" > /etc/agentero/relay.env)

install -m 644 agentero-relay.service /etc/systemd/system/
systemctl daemon-reload
systemctl enable --now agentero-relay
```

Caddy terminates TLS and proxies the WebSocket upgrade, see
`Caddyfile.example`. Open port 2054/tcp.

In the app, the relay address is `relay.example.com:2054`. The access key is the
value in `/etc/agentero/relay.env`. Without the settings page:

```bash
agentero settings set bridgeRelayEndpoint relay.example.com:2054 --string
agentero settings set bridgeRelayAccessKey --stdin --string --trim
```

## Optional: iroh relay for direct links

After pairing, both sides try a direct QUIC link. On the same network or over
public IPv6 that works without a relay. An
[iroh relay](https://github.com/n0-computer/iroh/tree/main/iroh-relay) next to
this one also connects them through NAT.

1. Install `iroh-relay` 1.5 as `/usr/local/bin/iroh-relay`, `iroh-relay.toml` as
   `/etc/agentero/iroh-relay.toml`, and `iroh-relay.service` as
   `/etc/systemd/system/agentero-iroh-relay.service`. Create the user
   `agentero-iroh-relay` the same way as above.
2. Put the certificate and key in `/etc/agentero/tls/`, or change the two
   `LoadCredential` paths in the unit.
3. Add two lines to `/etc/agentero/relay.env`. Both services read this file:

   ```ini
   IROH_RELAY_URL=https://relay.example.com:7843
   IROH_RELAY_ACCESS_TOKEN=<openssl rand -hex 32>
   ```

4. Open 7843/tcp and 7842/udp, then start `agentero-iroh-relay` and restart
   `agentero-relay`.

The iroh relay accepts only clients with this token and refuses to start without
one. The bridge relay tells the address and token to a computer that presented
the access key. The computer passes them to paired phones over the encrypted
channel.

## Change the key

- **Access key**: `RELAY_ACCESS_KEY` may hold several keys separated by commas.
  Add the new key, restart `agentero-relay`, enter it on every computer, then
  remove the old one and restart again.
- **iroh token**: change `IROH_RELAY_ACCESS_TOKEN` and restart both services.
  Then turn mobile access off and on again on each computer. Do this when a
  paired phone is lost: revoking it in the app ends its access to the computer,
  but the phone still knows the token.

## Protocol

- Host control channel: `/ws?v=2&serverId=agt_...&role=server`
- Client channel: `/ws?v=2&serverId=agt_...&role=client`
- Host data channel: `/ws?v=2&serverId=agt_...&role=server&connectionId=...`

The relay pairs a client with the host data channel and forwards text and binary
frames unchanged. A client whose computer is not connected is closed with 1013.

Control messages are `sync`, `connected` and `disconnected`, with camelCase
`connectionIds` / `connectionId`. `sync` comes first and carries
`directRelay: { url, token }` when an iroh relay is configured.

## Verify

```bash
curl -sS https://relay.example.com:2054/healthz

# without a key: 401
curl -sS -o /dev/null -w '%{http_code}\n' --http1.1 \
  -H 'Connection: Upgrade' -H 'Upgrade: websocket' \
  -H 'Sec-WebSocket-Version: 13' -H 'Sec-WebSocket-Key: MDEyMzQ1Njc4OWFiY2RlZg==' \
  'https://relay.example.com:2054/ws?v=2&serverId=agt_0123456789&role=server'

node test-relay.mjs   # local protocol test
```

`test-relay.mjs` starts the relay on a random local port. It checks that hosts
without a valid key are refused, then the control channel, client pairing, text
and binary forwarding, and disconnect messages.
