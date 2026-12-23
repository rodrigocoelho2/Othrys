<script>
	import { app } from '#lib/store.svelte.js';
	import { ago } from '#lib/format.js';
	import Spark from '#lib/Spark.svelte';

	let feed = $state(null);
	let error = $state('');
	let more = $state({});
	let tab = $state({});
	let editing = $state(false);
	let form = $state({ markets: '', rss: '', reddit: '', hackernews: true });
	let saving = $state(false);

	async function load() {
		try {
			const r = await fetch('/api/feed');
			if (!r.ok) throw new Error(await r.text());
			feed = await r.json();
			error = '';
		} catch (e) {
			error = String(e.message || e);
		}
	}
	$effect(() => {
		load();
		const t = setInterval(load, 10 * 60_000);
		return () => clearInterval(t);
	});

	const sources = $derived(feed?.sources ?? []);
	const rss = $derived(sources.filter((s) => s.kind === 'rss'));
	// Reddit now refuses readers without an account: what can't be read stays out of the way.
	const reddit = $derived(sources.filter((s) => s.kind === 'reddit' && !s.error));
	const blocked = $derived(sources.filter((s) => s.kind === 'reddit' && s.error));
	const hn = $derived(sources.find((s) => s.kind === 'hackernews'));
	const redditTab = $derived(reddit.find((s) => s.id === tab.reddit) ?? reddit[0]);

	const money = (v, cur) => {
		if (v == null) return '—';
		const digits = v < 10 ? 4 : v < 1000 ? 2 : 0;
		const n = v.toLocaleString('en-GB', { minimumFractionDigits: digits, maximumFractionDigits: digits });
		return cur === 'EUR' ? `€${n}` : cur === 'USD' ? `$${n}` : n;
	};

	async function openEdit() {
		const c = await (await fetch('/api/feed/config')).json();
		form = {
			markets: c.markets.map((m) => `${m.symbol} ${m.name}`).join('\n'),
			rss: c.rss.map((r) => `${r.url} ${r.title}`).join('\n'),
			reddit: c.reddit.join(', '),
			hackernews: c.hackernews
		};
		editing = true;
	}
	async function save(e) {
		e.preventDefault();
		saving = true;
		const lines = (t) => t.split('\n').map((l) => l.trim()).filter(Boolean);
		const split = (l) => {
			const i = l.search(/\s/);
			return i < 0 ? [l, l] : [l.slice(0, i), l.slice(i + 1).trim()];
		};
		const body = {
			markets: lines(form.markets).map((l) => {
				const [symbol, name] = split(l);
				return { symbol, name };
			}),
			rss: lines(form.rss).map((l) => {
				const [url, title] = split(l);
				return { url, title: title === url ? new URL(url).hostname : title };
			}),
			reddit: form.reddit.split(/[\s,]+/).map((s) => s.replace(/^\/?r\//, '').trim()).filter(Boolean),
			hackernews: form.hackernews
		};
		const r = await fetch('/api/feed/config', { method: 'PUT', headers: { 'X-Othrys': '1', 'Content-Type': 'application/json' }, body: JSON.stringify(body) });
		saving = false;
		if (!r.ok) {
			error = await r.text();
			return;
		}
		editing = false;
		feed = null;
		load();
	}
</script>

<svelte:head><title>Othrys — Feed</title></svelte:head>

<div class="head">
	<h1 class="ptitle">Feed</h1>
	{#if feed}<span class="muted sub">updated {ago(feed.updated)}</span>{/if}
	{#if app.actionsEnabled}<button type="button" class="btn" style="margin-left: auto" onclick={openEdit}>Edit feed</button>{/if}
</div>

{#if editing}
	<form class="card edit" onsubmit={save}>
		<label>Markets <span class="dim">— one per line: Yahoo symbol, then a name</span>
			<textarea class="mono" rows="5" bind:value={form.markets} placeholder="^GSPC S&P 500"></textarea>
		</label>
		<label>RSS feeds <span class="dim">— one per line: URL, then a title</span>
			<textarea class="mono" rows="3" bind:value={form.rss} placeholder="https://selfh.st/rss/ selfh.st"></textarea>
		</label>
		<div class="row">
			<label style="flex: 1">Subreddits<input class="mono" bind:value={form.reddit} placeholder="selfhosted, homelab" /></label>
			<label class="check"><input type="checkbox" bind:checked={form.hackernews} /> Hacker News</label>
		</div>
		<div class="row end">
			<button type="button" class="btn" onclick={() => (editing = false)}>Cancel</button>
			<button type="submit" class="btn primary" disabled={saving}>Save</button>
		</div>
	</form>
{/if}

{#if error}<div class="card err">{error}</div>{/if}

{#snippet items(src, key, limit = 8)}
	{#if src.error}
		<div class="srcerr">Couldn't load {src.title}: <span class="mono">{src.error}</span></div>
	{:else if !src.items.length}
		<div class="dim pad">Nothing here right now.</div>
	{:else}
		<ul class="items">
			{#each more[key] ? src.items : src.items.slice(0, limit) as it, i (it.url + i)}
				<li>
					<a class="title" href={it.url} target="_blank" rel="noopener noreferrer">{it.title}</a>
					<div class="meta">
						{#if it.ts}<span>{ago(it.ts)}</span>{/if}
						{#if it.meta}
							{#if it.comments_url}<a href={it.comments_url} target="_blank" rel="noopener noreferrer">{it.meta}</a>{:else}<span>{it.meta}</span>{/if}
						{/if}
						{#if it.domain}<span class="mono">{it.domain}</span>{/if}
					</div>
				</li>
			{/each}
		</ul>
		{#if src.items.length > limit}
			<button type="button" class="moreb" onclick={() => (more[key] = !more[key])}>{more[key] ? 'Show less' : `Show more (${src.items.length - limit})`}</button>
		{/if}
	{/if}
{/snippet}

{#if !feed && !error}
	<div class="card pad dim">Loading the feed…</div>
{:else if feed}
	<div class="cols">
		<div class="col">
			{#if feed.markets.length}
				<section class="card">
					<h2>Markets</h2>
					<ul class="markets">
						{#each feed.markets as m (m.symbol)}
							{@const up = (m.change_pct ?? 0) >= 0}
							<li>
								<a href={`https://finance.yahoo.com/quote/${encodeURIComponent(m.symbol)}`} target="_blank" rel="noopener noreferrer" class="mname">
									<span>{m.name}</span>
									<span class="dim mono sym">{m.symbol}</span>
								</a>
								<div class="spark">{#if m.spark.length > 2}<Spark fit values={m.spark} color={up ? '#3DD68C' : '#FF6B6B'} label={`${m.name} today`} />{/if}</div>
								<div class="num">
									{#if m.error}
										<span class="dim" title={m.error}>n/a</span>
									{:else}
										<span class="chg mono" class:down={!up}>{up ? '+' : ''}{m.change_pct?.toFixed(2) ?? '—'}%</span>
										<span class="mono price">{money(m.price, m.currency)}</span>
									{/if}
								</div>
							</li>
						{/each}
					</ul>
				</section>
			{/if}
			{#each rss as s (s.id)}
				<section class="card">
					<h2><a href={s.url} target="_blank" rel="noopener noreferrer">{s.title}</a></h2>
					{@render items(s, s.id, 6)}
				</section>
			{/each}
		</div>
		{#if reddit.length}
			<div class="col">
				<section class="card">
					<div class="tabs" role="tablist" aria-label="Subreddits">
						{#each reddit as r (r.id)}
							<button type="button" role="tab" aria-selected={redditTab?.id === r.id} class:on={redditTab?.id === r.id} onclick={() => (tab.reddit = r.id)}>{r.title}</button>
						{/each}
						{#if redditTab}<a class="dim open" href={redditTab.url} target="_blank" rel="noopener noreferrer">open ↗</a>{/if}
					</div>
					{#if redditTab}{@render items(redditTab, redditTab.id, 10)}{/if}
				</section>
			</div>
		{/if}
		{#if hn}
			<div class="col">
				<section class="card">
					<h2><a href={hn.url} target="_blank" rel="noopener noreferrer">Hacker News</a></h2>
					{@render items(hn, 'hn', 10)}
				</section>
			</div>
		{/if}
	</div>
	{#if blocked.length}
		<p class="dim" style="margin: 0; font-size: 13px">Reddit doesn't let apps read it without an account, so {#each blocked as b, i (b.id)}{i ? ' and ' : ''}<a href={b.url} target="_blank" rel="noopener noreferrer">{b.title}</a>{/each} {blocked.length > 1 ? 'are' : 'is'} hidden here.</p>
	{/if}
{/if}

<style>
	.cols { display: grid; grid-template-columns: repeat(auto-fit, minmax(320px, 1fr)); gap: 16px; align-items: start; }
	.col { display: flex; flex-direction: column; gap: 16px; min-width: 0; }
	h2 { font-size: 16px; padding: 14px 16px 10px; font-weight: 600; }
	h2 a { color: inherit; }
	.pad { padding: 16px; }
	.err { padding: 12px 16px; color: #ffb3b3; background: #2a1a1a; }
	.markets { list-style: none; margin: 0; padding: 0 16px 10px; }
	.markets li { display: grid; grid-template-columns: minmax(0, 1fr) 70px auto; align-items: center; gap: 12px; padding: 9px 0; border-top: 1px solid var(--line-soft); }
	.markets li:first-child { border-top: 0; }
	.mname { display: flex; flex-direction: column; color: var(--text); min-width: 0; text-decoration: none; }
	h2 a, .title, .meta a, .open { text-decoration: none; }
	.mname span:first-child { font-weight: 500; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
	.sym { font-size: 11px; }
	.spark { height: 28px; }
	.spark :global(svg) { height: 28px !important; }
	.num { display: flex; flex-direction: column; align-items: flex-end; }
	.chg { color: #7fe3b0; font-size: 13px; }
	.chg.down { color: #ff9c9c; }
	.price { font-size: 12px; color: var(--muted); }
	.items { list-style: none; margin: 0; padding: 0 16px 6px; }
	.items li { padding: 9px 0; border-top: 1px solid var(--line-soft); }
	.items li:first-child { border-top: 0; }
	.title { color: var(--text); font-size: 14px; line-height: 1.4; display: block; }
	.title:hover { color: #5ab0ff; }
	.meta { display: flex; flex-wrap: wrap; gap: 4px 10px; margin-top: 3px; font-size: 12px; color: var(--dim); }
	.meta a { color: var(--dim); }
	.meta a:hover { color: var(--text); }
	.moreb { display: block; width: 100%; background: none; border: 0; border-top: 1px solid var(--line-soft); color: var(--muted); padding: 10px; cursor: pointer; font: inherit; font-size: 12px; }
	.moreb:hover { color: var(--text); }
	.srcerr { padding: 4px 16px 14px; color: #ffb3b3; font-size: 13px; }
	.tabs { display: flex; align-items: center; gap: 4px; padding: 10px 12px; border-bottom: 1px solid var(--line); }
	.tabs button { background: none; border: 0; color: var(--muted); font: inherit; font-size: 13px; padding: 5px 10px; border-radius: 7px; cursor: pointer; }
	.tabs button.on { background: #222a36; color: var(--text); }
	.open { margin-left: auto; font-size: 12px; }
	.edit { padding: 16px; display: flex; flex-direction: column; gap: 12px; background: var(--panel2); }
	.edit label { display: flex; flex-direction: column; gap: 6px; font-size: 13px; }
	.edit textarea, .edit input:not([type='checkbox']) { background: var(--panel); border: 1px solid var(--line); border-radius: 8px; padding: 8px 10px; color: var(--text); font-size: 12.5px; outline: 0; }
	.row { display: flex; gap: 12px; align-items: flex-end; flex-wrap: wrap; }
	.row.end { justify-content: flex-end; }
	.check { flex-direction: row !important; align-items: center; gap: 8px !important; padding-bottom: 8px; }
</style>
