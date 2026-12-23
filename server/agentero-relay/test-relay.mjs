import { spawn } from "node:child_process";
import { once } from "node:events";
import { setTimeout as delay } from "node:timers/promises";
import { WebSocket } from "ws";

const PORT = 47831;
const KEY = "test-access-key-0123456789abcdef";
const DIRECT = {
	url: "https://relay.example.com:7843",
	token: "test-direct-token",
};

function start(env) {
	const relay = spawn(process.execPath, ["relay.mjs"], {
		env: { PATH: process.env.PATH, PORT: String(PORT), ...env },
		stdio: ["ignore", "pipe", "pipe"],
	});
	relay.stdout.on("data", (d) => process.stdout.write("[relay] " + d));
	relay.stderr.on("data", (d) => process.stderr.write("[relay:err] " + d));
	return relay;
}

const base = "ws://127.0.0.1:" + PORT + "/ws?v=2&serverId=agt_test123456";
function connect(url, key) {
	return new WebSocket(
		url,
		key ? { headers: { authorization: "Bearer " + key } } : {},
	);
}
function open(url, key) {
	return new Promise((resolve, reject) => {
		const ws = connect(url, key);
		ws.once("open", () => resolve(ws));
		ws.once("error", reject);
	});
}
/** The HTTP status a refused upgrade is answered with, or "open". */
function refusal(url, key) {
	return new Promise((resolve, reject) => {
		const ws = connect(url, key);
		ws.once("unexpected-response", (_req, res) => resolve(res.statusCode));
		ws.once("open", () => {
			ws.close();
			resolve("open");
		});
		ws.once("error", reject);
	});
}
function next(ws, timeout = 3000) {
	return new Promise((resolve, reject) => {
		const timer = setTimeout(() => reject(new Error("timeout")), timeout);
		ws.once("message", (data, isBinary) => {
			clearTimeout(timer);
			resolve({ data: isBinary ? data : data.toString(), isBinary });
		});
	});
}

let relay;
function fail(message) {
	console.error("FAIL:", message);
	relay?.kill("SIGKILL");
	process.exit(1);
}

try {
	for (const RELAY_ACCESS_KEY of ["", "too-short"]) {
		const [code] = await once(start({ RELAY_ACCESS_KEY }), "exit");
		if (code !== 1)
			fail(`started with the key ${JSON.stringify(RELAY_ACCESS_KEY)}`);
	}

	relay = start({
		RELAY_ACCESS_KEY: "retired-access-key-0123456789, " + KEY,
		IROH_RELAY_URL: DIRECT.url,
		IROH_RELAY_ACCESS_TOKEN: DIRECT.token,
	});
	await delay(400);

	const host = base + "&role=server";
	for (const [url, key] of [
		[host, undefined],
		[host, "wrong-access-key-0123456789abcd"],
		[host + "&connectionId=any", undefined],
	]) {
		const status = await refusal(url, key);
		if (status !== 401) fail(`host without a valid key got ${status}`);
	}

	const early = await open(base + "&role=client");
	const [closeCode] = await once(early, "close");
	if (closeCode !== 1013)
		fail("client without a host was closed with " + closeCode);

	const control = await open(host, KEY);
	const sync = JSON.parse((await next(control)).data);
	if (sync.type !== "sync" || !Array.isArray(sync.connectionIds))
		fail("control did not receive sync: " + JSON.stringify(sync));
	if (
		sync.directRelay?.url !== DIRECT.url ||
		sync.directRelay?.token !== DIRECT.token
	)
		fail("sync does not name the direct relay: " + JSON.stringify(sync));

	const health = await fetch("http://127.0.0.1:" + PORT + "/healthz");
	const healthText = await health.text();
	if (healthText !== '{"ok":true}')
		fail("health check tells more than ok: " + healthText);

	const client = await open(base + "&role=client");
	const connected = JSON.parse((await next(control)).data);
	if (connected.type !== "connected" || !connected.connectionId)
		fail("control did not receive connected: " + JSON.stringify(connected));

	const data = await open(
		host + "&connectionId=" + connected.connectionId,
		KEY,
	);
	client.send("hello-relay");
	const forwarded = await next(data);
	if (forwarded.data !== "hello-relay")
		fail("client -> host forwarding failed: " + forwarded.data);

	data.send(Buffer.from([1, 2, 3, 4]));
	const back = await next(client);
	if (!back.isBinary || back.data[0] !== 1 || back.data[3] !== 4)
		fail("host -> client binary forwarding failed");

	client.close();
	const disconnected = JSON.parse((await next(control)).data);
	if (
		disconnected.type !== "disconnected" ||
		disconnected.connectionId !== connected.connectionId
	)
		fail(
			"control did not receive disconnected: " + JSON.stringify(disconnected),
		);

	control.close();
	data.close();
	console.log("PASS relay protocol");
	relay.kill("SIGTERM");
	process.exit(0);
} catch (error) {
	console.error("ERROR:", error);
	relay?.kill("SIGKILL");
	process.exit(1);
}
