// Google Drive plugin: lists, searches and downloads Drive files.
//
// The host owns the OAuth grant. `agentero.net.*` attaches the Bearer token for
// us when we name the `drive` secret, so no token ever reaches this file.

const DRIVE = "https://www.googleapis.com/drive/v3";
const FOLDER = "application/vnd.google-apps.folder";

/** Ask the host for connected accounts; returns the default one when present. */
async function accounts() {
	return agentero.call("oauth.accounts", { key: "drive" });
}

/**
 * Build Drive list arguments.
 *
 * `folder` scopes to one folder; `search` matches a name. Both are combined
 * with `and` so a search inside a folder stays inside it.
 */
function query({ folder, search }) {
	const clauses = ["trashed = false"];
	if (folder) clauses.push(`'${folder.replace(/'/g, "\\'")}' in parents`);
	if (search) {
		const escaped = search.replace(/\\/g, "\\\\").replace(/'/g, "\\'");
		clauses.push(`name contains '${escaped}'`);
	}
	return clauses.join(" and ");
}

/** One page of Drive files, shaped like the built-in Drive browser. */
async function list({ folder, search, page, account } = {}) {
	// The worker runtime is not a browser: no URLSearchParams, so build the
	// query string by hand.
	const params = [
		["q", query({ folder, search })],
		[
			"fields",
			"nextPageToken,files(id,name,mimeType,size,modifiedTime,webViewLink)",
		],
		["pageSize", "100"],
		["orderBy", "folder,name"],
	];
	if (page) params.push(["pageToken", page]);
	const search_ = params
		.map(([key, value]) => `${key}=${encodeURIComponent(value)}`)
		.join("&");
	const url = `${DRIVE}/files?${search_}`;
	const response = await agentero.net.fetch(url, { secret: "drive", account });
	if (!response.ok) throw new Error(`drive_http_${response.status}`);
	const body = await response.json();
	return {
		files: (body.files ?? []).map((file) => ({
			id: file.id,
			name: file.name ?? "",
			mimeType: file.mimeType ?? "",
			isFolder: file.mimeType === FOLDER,
			// Drive omits `size` for Google-native documents, which have no byte size.
			size: file.size ? Number(file.size) : null,
			modifiedTime: file.modifiedTime ?? null,
			webViewLink: file.webViewLink ?? null,
		})),
		nextPageToken: body.nextPageToken ?? null,
	};
}

/**
 * Download one file into the Vault.
 *
 * Google-native documents (Docs, Sheets) have no binary form at this endpoint;
 * the host returns the export error and we surface it as `drive_not_binary`.
 */
async function download({ file, path, account }) {
	const url = `${DRIVE}/files/${encodeURIComponent(file)}?alt=media`;
	const result = await agentero.net.download(url, path, {
		secret: "drive",
		account,
	});
	return { path: result.path, bytes: result.bytes, sha256: result.sha256 };
}

export const cli = {
	async accounts() {
		const reply = await accounts();
		return {
			accounts: (reply.accounts ?? []).map((account) => ({
				id: account.id,
				label: account.label,
				status: account.status,
				scopeStale: account.scopeStale === true,
				isDefault: account.isDefault === true,
			})),
		};
	},
	list,
	download,
};
