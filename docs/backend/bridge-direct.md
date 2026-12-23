# Bridge direct transport and shared Rust client

The desktop Host and Rust clients share the Bridge protocol and iroh transport. The existing WSS Relay handles bootstrap and compatibility as described in [bridge.md](bridge.md). Windows fixtures cover online and offline handshakes. Real-device NAT traversal and mobile multicast remain to be verified.

## Shared crate and Android clients

The phone and tablet use the same Tauri Android build and Bridge lifecycle. The Android Tauri project depends directly on `crates/agentero-bridge`. Both call Tauri client commands backed by the managed `BridgeClientController`. Tablet presentation uses the React desktop workspace. A previously paired Tauri client connects online once to save the Host's endpoint ID for offline discovery.

The default `client` feature exposes the client controller. The desktop workspace also enables `host` for the iroh listener and authenticated session admission. The mobile adapter forwards connection, pairing, progress, path/RTT, and remote Host events to React. Host RPC still dispatches against the Vault selected when Bridge started, with the existing writing and Agent event filters.

### PDF reads

Phone and tablet use the same React Bridge PDF loader in `src/lib/bridge/pdf.ts`, backed by the existing Host version and 256 KiB chunk RPCs. The tablet migration keeps this path for its viewer and cache. The former Rust facade's parallel PDF downloader was removed.

### Android local-network discovery

The Rust mDNS lookup receives Wi-Fi multicast on UDP 5353. The Android manifest includes `CHANGE_WIFI_MULTICAST_STATE` and the foreground activity holds a `WifiManager.MulticastLock` between `onStart` and `onStop`. This removes the Android Wi-Fi multicast receive filter while the app is visible. It grants neither pairing nor Bridge access. The current Android build does not opt into the Android 16 local-network permission test. Recheck the platform's local-network runtime permission when moving to target SDK 37 or higher. Verify the Android feature on a real phone and tablet, including resuming the app and reconnecting with internet access disabled. [Android multicast API](https://developer.android.com/reference/android/net/wifi/WifiManager.MulticastLock) · [Local network permission](https://developer.android.com/privacy-and-security/local-network-permission)

## Remote invoke design

The initial tablet workspace methods share the Host's selected Vault. `vault_info` returns `vaultId`, `vaultName` and supported P0 capabilities. It reuses the Vault UUID persisted in `.agentero/vault.json`. `paper_list` accepts `{ projection: "desktop" }` for deduplication by paper ID and `has_pdf`. Calls with the existing phone arguments still return raw catalog rows.

`vault_tree_build`, `vault_tree_children` and `paper_open_bundle` use the desktop DTOs with Vault-relative resource paths. The lazy tree accepts `{ dirPath: "" }` for the root. `paper_page_counts`, `paper_reading_activity_batch` and `catalog_list_properties` reuse desktop catalog and sidecar readers. `agent_list_skills` exposes Vault skill metadata and `agent_resolve_citation` resolves Vault-local links. `agent_warm` uses the Host's enabled Agent registry and runs with the paired Vault as the working directory. The response includes the current model and usage when available.

WSS and offline QUIC forward `agent:models`, `agent:effort`, `agent:collaboration`, `agent:fast-mode`, `agent:commands`, `agent:session-info`, `agent:ask-user-request`, `agent:elicitation-request` and `agent:registry-changed`. Run events follow the subscribed Agent session. Warm-up events go to the requesting connection. `vault:file-changed` projects the desktop watcher's paths and rename pairs into the paired Vault. Paper imported, assets-ready and renamed facts are filtered by the source Vault and use its stable Vault UUID in the remote payload.

Start with the command and event inventory from the tablet. Register a compile-time allowlist keyed by the public command name. Each entry has an operation class (Vault read, Vault write, or Agent action), typed input validation, and a handler that receives the authenticated device and the Host's selected Vault context. The existing Tauri commands and remote handlers should share ordinary Rust feature functions. Tauri-only concerns such as `State`, `Window`, dialogs, and IPC types stay in the Tauri adapter. Commands already shaped as pure feature functions can be registered directly. Add narrow adapters for the rest. Unknown commands, machine-wide settings, credentials, arbitrary paths, and unrestricted shell execution are outside this registry.

Both WSS and offline QUIC must use the same authorization decision. Writes and Agent operations require an active paired, authenticated device. Attach the device ID and a revocation signal to the session, stop accepting and forwarding work on revocation, and close every associated WSS/QUIC stream. A write past its atomic commit point stays committed. Cancel work that has yet to commit where the handler supports cancellation. Preserve request IDs on transport fallback so retries can retrieve the original result without repeating a mutation. Implementation of the expanded registry and cross-transport revocation waits for the command inventory.

Define forwarding rules for each event alongside the registry. Filter by selected Vault and the requesting device's Agent session, job, or subscription. Translate only approved `bridge:event:*` events into desktop React subscriptions. Give reconnecting clients a bounded catch-up cursor or a fresh snapshot where rebuilding state is cheaper than replaying events.

## iroh transport

The user's WSS relay performs bootstrap, E2EE setup, and the existing Ed25519 device approval. The Host then sends an encrypted `direct_offer` with its iroh endpoint ID, one-use token, IP hints from iroh, and the private iroh relay's URL and token. The iroh endpoint enables IP and that relay, plus Agentero's local mDNS service. Public relays and public discovery are disabled.

The app has no built-in iroh relay. The WSS relay names one in `sync.directRelay` (`url`, `token`) to a Host that presented the access key, and the Host's endpoint, bound without a relay, adds it then (`DirectHost::set_relay`). Without `directRelay`, the offer carries an empty `relay_url` and only the local network and public IPv6 are left. The field is always sent, because clients before 0.16.31 cannot read an offer without it. Those clients ignore `relay_token`; a relay that asks for one refuses them, and they stay on a direct path or the WSS relay. iroh reads the token only when it first connects to a relay, so a changed token needs mobile access turned off and on again.

QUIC authenticates the Host endpoint key. The Host checks the single-use token before accepting a direct link. Sequenced Bridge frames retain the existing E2EE cipher and cumulative ACK protocol. The iroh path stream reports the selected IP or relay route and RTT.

One iroh endpoint races candidate paths, uses QAD and the private relay to coordinate NAT traversal, and migrates the live QUIC connection on network changes. iroh's default RTT policy can select a public direct path over a LAN path. Agentero's selector ranks established paths by on-link IP, other direct IP, then iroh relay. On-link checks use the active interface prefixes from netwatch and the path's local address when iroh reports it. Within each tier iroh's 3 ms IPv6 bias and 5 ms switching threshold are retained. iroh still owns address discovery, path validation, hole punching and migration. Bridge keeps the WSS fallback, fresh-offer backoff, one-use token and ACK/retransmit state. The path event reports the selected route, RTT and probe diagnostics.

## Offline local discovery

iroh 1.5 does not contain an mDNS feature. Its own `address_lookup` API accepts separate lookup implementations. The n0 `iroh-mdns-address-lookup` crate (0.6.1, MIT OR Apache-2.0) implements the local discovery side and advertises endpoint IDs, IP addresses, and optionally one relay URL. It has no iroh feature flag. The crate can discover addresses without a relay or internet connection. It does not enforce Agentero pairing. mDNS records are public to the local network, so never put device names, Vault paths, or credentials in user data.

1. The Host persists a separate iroh signing key in its existing private Bridge identity file. Loading an older identity adds the key and preserves the existing X25519 key and server ID.
2. The paired client saves the Host endpoint ID from the encrypted online offer. If WSS fails or closes, it looks up that ID over mDNS and opens an IP-only QUIC connection. The client does not advertise. The Host broadcasts its endpoint ID, addresses, and at most one relay URL. It sends neither the display name nor Vault metadata.
3. QUIC pins the Host's endpoint identity. The Host checks its paired-device registry and issues a nonce. The client signs the nonce, both endpoints, the device ID, and its fresh X25519 public key using its existing Ed25519 device key. Unknown and revoked devices are rejected before any RPC. Both sides confirm the fresh `SessionCipher` with an encrypted Ping/Pong exchange.
4. The Host listener runs independently of WSS. Stopping Bridge closes the endpoint. Revoking a device closes its active offline session and blocks subsequent handshakes.

The mDNS dependency supplies addresses without authentication. Pairing, endpoint pinning and proof of possession enforce admission. Online upgrades continue to use the WSS-issued one-use token.

## VPS relay

The iroh relay is optional and runs beside the WSS relay. Setup, access rules and key changes are in `server/agentero-relay/README.md`; the templates are `iroh-relay.toml` and `iroh-relay.service` in the same folder.

- `7843/TCP` serves iroh Relay over TLS.
- `7842/UDP` serves QUIC address discovery (QAD).
- `7844/TCP` remains loopback-only.
- Clients need `IROH_RELAY_ACCESS_TOKEN`. The relay refuses to start without it.
- systemd hands the certificate and key to the service as credentials. They stay on the server.
- Add firewall rules only. Preserve Caddy and the existing WSS Relay. Back up system configuration first.


The iroh endpoint resolves the relay's A and AAAA records through Cloudflare DNS over HTTPS first and falls back to system resolution if DoH fails. Names only a local resolver can know (no dot, `.local`, `.lan`, `.internal`, `.home.arpa`, `.localhost`) go to system DNS alone. The relay URL and TLS hostname stay unchanged. A completed iroh report with no IPv4 or IPv6 mapping adds a QAD diagnostic to `bridge:path`, with a prompt to check DNS and UDP reachability. A report that is still pending does not count as a failed mapping.

On 2026-11-25, a Windows endpoint using the production resolver connected to the TLS relay and obtained an IPv4 QAD mapping. The local path-policy test ranked a route on the same /23 ahead of an off-subnet route and the relay, and verified that a different local interface did not qualify the remote as on-link.

Set the relay's name to `DIRECT` in the proxy and exclude it from fake-IP DNS. The iroh endpoints need `7842/UDP` for QAD and `7843/TCP` for the TLS relay. Keep `2054/TCP` available for the existing WSS pairing and fallback path. Direct DNS resolution does not change how a VPN or proxy routes the resulting packets.

To roll back, disable and stop `agentero-iroh-relay`, remove its unit, config, and binary, and reload systemd. Check `ufw status numbered` and delete the entries for 7843/tcp and 7842/udp in descending order. The shared TLS certificate and the legacy services stay in service.

## Compatibility and replication assessment

iroh-relay cannot replace the Node WebSocket relay as a drop-in. It does not implement the current `/ws` protocol, connection IDs, pairing bootstrap, or Agentero device approval. Older clients require WSS. Keep both services until desktop, Android, and tablet have migrated, device tests pass, and a legacy upgrade path exists.

For read state and tags, the least complex initial option is to keep the Host authoritative and use the existing RPC. If edits must queue and converge while disconnected, an HLC + LWW register per read flag and per tag membership is a small data model. A register for the whole tag set would lose unrelated concurrent edits. HLC + LWW still requires well-tested clock handling, tombstones, and compaction. Keep the existing JSON annotations as a materialized view and preserve stable IDs. This section proposes storage choices only.

The figures below are published compressed source archives and counts of required direct dependencies, excluding optional and development dependencies. They describe dependency scope. Android/iOS linked-size deltas and retained history size need measurements using representative annotation data and the production release profiles.

- **Automerge 0.12.0** has a 400 KiB source archive and 16 required direct dependencies. It supplies causal history and conflict-free maps, lists, and text through Rust. Agentero would add a document/change store, run sync over the Bridge, and project Automerge values into `annotations.json`. Its native document format and history give richer merge semantics than read flags and tag membership require. [Package](https://crates.io/crates/automerge/0.12.0) · [Source](https://github.com/automerge/automerge)
- **Loro 1.19.0** has a 477 KiB source archive and 9 required direct dependencies, including its own internal crates. Its Rust containers, snapshots, and updates are a fit for text and ordered annotations. Agentero still needs to transport updates, choose a schema for stable annotation IDs, and export the same JSON projection. [Package](https://crates.io/crates/loro/1.19.0) · [Source](https://github.com/loro-dev/loro)
- **iroh-docs 0.101.0** has a 168 KiB source archive and 29 required direct dependencies, including iroh 1, iroh-blobs, and iroh-gossip. It offers iroh-native replication for signed key/value entries with blob content. Agentero would need a document store, a ticket/author mapping aligned with existing Bridge authorization, and a JSON projection. Storing an entire annotation file as a blob does not merge field edits. [Package](https://crates.io/crates/iroh-docs/0.101.0) · [Source](https://github.com/n0-computer/iroh-docs)
- **Yrs** is a candidate when a Yjs web client needs to share the same data. It uses Yjs updates and likewise requires schema and JSON conversion. Revisit Automerge, Loro, or Yrs for concurrent writing or annotation editing that requires causal merges. [Source](https://github.com/y-crdt/y-crdt)

### JavaScript or Rust for the shared Tauri UI

Automerge's JS package and Loro's `loro-crdt` package use WebAssembly. Either can reuse one editor binding across desktop and tablet. JS is a good fit when the active editor needs direct incremental updates and an existing editor adapter provides them. Durable sync would also need to coordinate WebView lifetimes, multiple windows, persistent storage, and transfer of update bytes over Tauri IPC. Measure both compressed WASM distribution size and cold-start cost on Android; crate download sizes cannot predict that result.

For durable Vault state and Bridge replication, prefer Rust as the single authority if a CRDT is adopted. It owns the Vault filesystem, selected session, and transport while React renders snapshots and emits typed operations. The same Rust core serves both Tauri platforms and can run without a WebView. Measure stripped Android and desktop binary deltas, native memory, IPC update size, and JSON export cost against any JS candidate. Keep `annotations.json` as the import/export projection regardless of where the CRDT runs, and use stable annotation IDs when translating edits. Existing scalar metadata can stay on the Host RPC. [Automerge JS](https://github.com/automerge/automerge/tree/main/javascript) · [Loro JS](https://github.com/loro-dev/loro/tree/main/crates/loro-wasm)

## Verification

The Windows fixtures exercise authenticated iroh loopback, unreachable Relay with mDNS, unpaired and revoked devices, and an online WebSocket pairing followed by an offline QUIC RPC without restarting the client. The deployed relay test forces relay-only QUIC and checks QAD independently.

For device acceptance, pair each mobile client online first. Put the Host and a client behind independent NATs, then check that `bridge:path` moves from relay to direct. Block UDP on the client network and verify relay fallback. With the Host and client on the same Wi-Fi, interrupt WSS and verify that mDNS establishes a session with internet access unavailable. Check that a revoked device is denied. Restore connectivity, switch Wi-Fi during a PDF download or Agent stream, and check path/RTT events and RPC completion.
