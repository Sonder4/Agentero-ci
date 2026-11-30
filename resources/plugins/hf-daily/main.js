export const cli = {
	async daily(args) {
		const params = [`limit=${encodeURIComponent(args.limit ?? 20)}`];
		if (args.date) params.push(`date=${encodeURIComponent(args.date)}`);
		const response = await agentero.net.fetch(
			`https://huggingface.co/api/daily_papers?${params.join("&")}`,
		);
		if (!response.ok)
			throw new Error(`Hugging Face returned HTTP ${response.status}`);
		const papers = await response.json();
		return {
			items: papers.map((item) => ({
				id: item.paper?.id ?? null,
				title: item.title ?? item.paper?.title ?? "",
				upvotes: item.paper?.upvotes ?? null,
			})),
		};
	},
};
