<script>
	import { page } from '$app/state';
	import { app, stacksOf, readStack, saveStack } from '#lib/store.svelte.js';
	import { nodeColor, ago } from '#lib/format.js';
	import RunView from '#lib/RunView.svelte';

	const node = $derived(page.params.node);
	const project = $derived(decodeURIComponent(page.params.project));
	const stack = $derived(stacksOf(app.nodes).find((s) => s.node === node && s.name === project));

	let info = $state(null);
	let error = $state('');
	let tab = $state(0);
	let drafts = $state([]);
	let saving = $state(false);
	let saved = $state('');
	let runs = $state([]);
	let confirming = $state(null);
	let seq = 0;

	async function load() {
		error = '';
		try {
			info = await readStack(node, project);
			drafts = info.files.map((f) => f.data);
			tab = Math.min(tab, Math.max(0, info.files.length - 1));
		} catch (e) {
			error = e.message;
		}
	}
	$effect(() => {
		node;
		project;
		if (app.actionsEnabled) load();
	});

	const file = $derived(info?.files[tab]);
	const dirty = $derived(info ? info.files.map((f, i) => drafts[i] !== f.data) : []);
	const anyDirty = $derived(dirty.some(Boolean));

	async function save() {
		if (!file || !dirty[tab] || saving) return;
		saving = true;
		saved = '';
		error = '';
		try {
			await saveStack(node, project, file.path, drafts[tab]);
			info.files[tab].data = drafts[tab];
			saved = `Saved ${file.path.split('/').pop()} (the old one is kept as .bak)`;
		} catch (e) {
			error = e.message;
		} finally {
			saving = false;
		}
	}
	function onkey(e) {
		if ((e.ctrlKey || e.metaKey) && e.key === 's') {
			e.preventDefault();
			save();
		}
		// Tab inserts two spaces instead of leaving the editor.
		if (e.key === 'Tab' && !e.shiftKey) {
			e.preventDefault();
			const t = e.currentTarget;
			const [a, b] = [t.selectionStart, t.selectionEnd];
			drafts[tab] = drafts[tab].slice(0, a) + '  ' + drafts[tab].slice(b);
			requestAnimationFrame(() => (t.selectionStart = t.selectionEnd = a + 2));
		}
	}

	const ACTIONS = [
		{ id: 'pull', label: 'Pull', tip: 'Download newer images' },
		{ id: 'up', label: 'Up -d', tip: 'Create or update the containers', primary: true },
		{ id: 'restart', label: 'Restart', tip: 'Restart every container' },
		{ id: 'stop', label: 'Stop', tip: 'Stop every container', danger: true },
		{ id: 'down', label: 'Down', tip: 'Stop and remove the containers (volumes stay)', danger: true }
	];
	function run(a) {
		if (a.danger && confirming !== a.id) {
			confirming = a.id;
			setTimeout(() => confirming === a.id && (confirming = null), 4000);
			return;
		}
		confirming = null;
		if (anyDirty && a.id === 'up' && !confirm('There are unsaved changes. Run up -d with the saved file?')) return;
		runs = [{ id: ++seq, action: a.id }, ...runs].slice(0, 4);
	}
</script>

<svelte:head><title>Othrys — {project}</title></svelte:head>

<div class="head">
	<a class="back" href="/stacks" aria-label="Back to stacks">
		<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M15 5l-7 7 7 7" /></svg>
	</a>
	<div style="min-width: 0; flex: 1">
		<h1 style="font-size: 26px; letter-spacing: -0.02em">{project}</h1>
		<div class="dim" style="font-size: 13px; display: flex; gap: 8px; align-items: center; flex-wrap: wrap">
			<span class="dot" style="background: {nodeColor(node)}"></span>{node}
			{#if info?.dir}<span class="mono" style="overflow-wrap: anywhere">{info.dir}</span>{/if}
		</div>
	</div>
	{#if stack}
		<span class="pill" class:okp={stack.running === stack.containers.length && stack.running} class:warnp={stack.running && stack.running < stack.containers.length}>{stack.running} / {stack.containers.length} running</span>
	{/if}
</div>

{#if !app.actionsEnabled}
	<div class="card pad dim">Sign in with Discord to see and edit stacks.</div>
{:else}
	{#if stack}
		<div class="card conts">
			{#each stack.containers as c (c.id)}
				<a class="cont" href={`/nodes/${node}`}>
					<span class="dot" style="background: {c.state === 'running' ? 'var(--green)' : c.state === 'restarting' ? 'var(--yellow)' : '#5c6675'}"></span>
					<span class="mono">{c.name}</span>
					<span class="dim">{c.status}</span>
				</a>
			{/each}
		</div>
	{/if}

	{#if info?.note}<div class="card note">{info.note}</div>{/if}

	<div class="actions">
		{#each ACTIONS as a (a.id)}
			<button
				type="button"
				class="btn"
				class:primary={a.primary}
				class:danger={confirming === a.id}
				title={a.tip}
				disabled={!info?.editable || !stack?.connected}
				onclick={() => run(a)}>{confirming === a.id ? `Click again to ${a.label.toLowerCase()}` : a.label}</button
			>
		{/each}
	</div>

	{#each runs as r (r.id)}
		<section class="card" style="overflow: hidden">
			<RunView {node} {project} action={r.action} />
		</section>
	{/each}

	{#if error}<div class="card err">{error}</div>{/if}

	{#if info}
		<section class="card editor">
			<div class="tabs">
				{#each info.files as f, i (f.path)}
					<button type="button" class:on={tab === i} onclick={() => (tab = i)} class="mono">
						{f.path.split('/').pop()}{#if dirty[i]}<span class="dirty" aria-label="unsaved">•</span>{/if}
					</button>
				{/each}
				<span class="dim mono fpath">{file?.path}</span>
				<span class="dim" style="font-size: 12px">{saved || (file?.mtime ? `changed ${ago(file.mtime)}` : '')}</span>
				<button type="button" class="btn primary sm" disabled={!info.editable || !dirty[tab] || saving} onclick={save}>{saving ? 'Saving…' : 'Save'}</button>
			</div>
			{#if file}
				<textarea
					class="mono code"
					spellcheck="false"
					aria-label="Contents of {file.path}"
					readonly={!info.editable}
					bind:value={drafts[tab]}
					onkeydown={onkey}
				></textarea>
			{/if}
			{#if info.env_files.length}<div class="dim envs">Env file: <span class="mono">{info.env_files.join(', ')}</span> (not shown: it may hold secrets)</div>{/if}
		</section>
	{:else if !error}
		<div class="card pad dim">Reading the compose file from {node}…</div>
	{/if}
{/if}

<style>
	.head { display: flex; align-items: center; gap: 12px; flex-wrap: wrap; }
	.back { width: 40px; height: 40px; display: inline-flex; align-items: center; justify-content: center; border-radius: 10px; border: 1px solid var(--line); background: var(--panel2); color: var(--muted); }
	.back svg { width: 18px; height: 18px; fill: none; stroke: currentColor; stroke-width: 1.8; stroke-linecap: round; stroke-linejoin: round; }
	.pill { font-size: 12px; font-weight: 600; padding: 5px 11px; border-radius: 12px; background: #1a202b; color: var(--muted); }
	.okp { background: #12301f; color: #7fe3b0; }
	.warnp { background: #2a2112; color: #f2c94c; }
	.pad { padding: 16px; }
	.conts { display: flex; flex-direction: column; padding: 4px 0; }
	.cont { display: flex; align-items: center; gap: 10px; padding: 8px 16px; color: var(--text); text-decoration: none; font-size: 13px; }
	.cont .dim { margin-left: auto; font-size: 12px; white-space: nowrap; }
	.cont:hover { background: #18202b; }
	.note { padding: 12px 16px; background: #1b2433; border-color: #2f4566; color: #c8d8ef; font-size: 13px; }
	.actions { display: flex; flex-wrap: wrap; gap: 8px; }
	.actions .btn { min-height: 40px; }
	.btn.danger { background: #3a1c1c; border-color: #ff6b6b88; color: #ffb3b3; }
	.err { padding: 12px 16px; background: #2a1a1a; color: #ffb3b3; }
	.editor { overflow: hidden; display: flex; flex-direction: column; }
	.tabs { display: flex; align-items: center; gap: 6px; padding: 8px 10px; border-bottom: 1px solid var(--line); flex-wrap: wrap; }
	.tabs > button:not(.btn) { background: none; border: 0; color: var(--muted); font-size: 12.5px; padding: 6px 10px; border-radius: 7px; cursor: pointer; }
	.tabs > button.on { background: #222a36; color: var(--text); }
	.dirty { color: var(--yellow); margin-left: 4px; }
	.fpath { font-size: 11px; margin-left: auto; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; max-width: 40%; }
	.btn.sm { height: 32px; padding: 0 12px; }
	.code { width: 100%; min-height: 460px; box-sizing: border-box; resize: vertical; border: 0; outline: 0; padding: 14px 16px; background: #0a0d12; color: #c9d1dc; font-size: 12.5px; line-height: 1.6; tab-size: 2; white-space: pre; }
	.envs { padding: 8px 16px; font-size: 12px; border-top: 1px solid var(--line-soft); }
	@media (max-width: 760px) {
		.fpath { display: none; }
		.code { min-height: 360px; font-size: 12px; }
		.actions .btn { flex: 1 1 calc(50% - 8px); }
	}
</style>
