import { createStore } from "zustand/vanilla";
import type { PluginArgumentProperty, PluginArgumentSchema } from "./api";

type ArgumentRequest = {
	id: number;
	pluginId: string;
	title: string;
	schema: PluginArgumentSchema;
	resolve: (value: Record<string, unknown> | null) => void;
};

export const pluginArgumentStore = createStore<{
	request: ArgumentRequest | null;
}>(() => ({ request: null }));
let nextId = 0;

export function requestPluginArguments(
	pluginId: string,
	title: string,
	schema: PluginArgumentSchema,
): Promise<Record<string, unknown> | null> {
	return new Promise((resolve) => {
		settlePluginArguments(null);
		pluginArgumentStore.setState({
			request: { id: ++nextId, pluginId, title, schema, resolve },
		});
	});
}

export function settlePluginArguments(
	value: Record<string, unknown> | null,
): void {
	const request = pluginArgumentStore.getState().request;
	pluginArgumentStore.setState({ request: null });
	request?.resolve(value);
}

export function cancelPluginArguments(pluginId?: string): void {
	const request = pluginArgumentStore.getState().request;
	if (request && (!pluginId || request.pluginId === pluginId))
		settlePluginArguments(null);
}

/** Text representation used for form fields, including enum values. */
export function formatArgument(
	value: unknown,
	property: PluginArgumentProperty,
): string {
	if (property.enum || property.type !== "string") return JSON.stringify(value);
	return String(value);
}

export function initialPluginArguments(
	schema: PluginArgumentSchema,
): Record<string, string> {
	const values: Record<string, string> = {};
	for (const [name, property] of Object.entries(schema.properties ?? {})) {
		if (property.default !== undefined)
			values[name] = formatArgument(property.default, property);
	}
	return values;
}

/** Parse UI text into JSON values; the host applies the full schema again. */
export function parsePluginArguments(
	schema: PluginArgumentSchema,
	values: Record<string, string>,
): Record<string, unknown> {
	const result: Record<string, unknown> = {};
	for (const [name, property] of Object.entries(schema.properties ?? {})) {
		const raw = values[name];
		if (raw === undefined) {
			if (schema.required?.includes(name)) throw new Error(name);
			continue;
		}
		if (
			raw.trim() === "" &&
			property.type !== "string" &&
			!schema.required?.includes(name)
		)
			continue;
		let value: unknown;
		try {
			value =
				property.type === "string" && !property.enum ? raw : JSON.parse(raw);
		} catch {
			throw new Error(name);
		}
		const type = property.type;
		const valid =
			type === "null"
				? value === null
				: type === "array"
					? Array.isArray(value)
					: type === "object"
						? value !== null &&
							typeof value === "object" &&
							!Array.isArray(value)
						: type === "integer"
							? typeof value === "number" && Number.isSafeInteger(value)
							: type === "number"
								? typeof value === "number" && Number.isFinite(value)
								: typeof value === type;
		if (
			!valid ||
			(typeof value === "number" &&
				((property.minimum !== undefined && value < property.minimum) ||
					(property.maximum !== undefined && value > property.maximum))) ||
			(property.enum &&
				!property.enum.some(
					(choice) => JSON.stringify(choice) === JSON.stringify(value),
				))
		) {
			throw new Error(name);
		}
		result[name] = value;
	}
	return result;
}
