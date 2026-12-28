<script>
	import { page } from '$app/state';
	import { goto } from '$app/navigation';
	import { app, files } from '#lib/store.svelte.js';
	import { bytes, date, mode, nodeColor } from '#lib/format.js';

	const EDIT_LIMIT = 2 * 1024 * 1024;

	const nodes = $derived(app.nodes.filter((n) => n.info?.file_roots?.length));
	const node = $derived(page.url.searchParams.get('node') ?? nodes[0]?.name);
	const roots = $derived(app.nodes.find((n) => n.name === node)?.info?.file_roots ?? []);
	const urlPath = $derived(page.url.searchParams.get('path'));

	let listing = $state(null);
	let error = $state(null);
	let loading = $state(false);
	let notice = $state(null);

	// Editor
	let open = $state(null); // { path, text, original, binary, size }
	let saving = $state(false);
	const dirty = $derived(open && !open.binary && open.text !== open.original);

	// Formulários inline: { kind: 'mkdir'|'newfile'|'rename', value, target }
	let form = $state(null);
	let confirmDelete = $state(null);
	let uploadInput = $state();

	function go(path) {
		const q = new URLSearchParams({ node });
		if (path) q.set('path', path);
		goto(`/files?${q}`, { keepFocus: true, noScroll: true });
	}

	async function load(n, path) {
		if (!n || !path) return;
		loading = true;
		error = null;
		try {
			listing = await files.list(n, path);
		} catch (e) {
			error = e.message;
			listing = null;
		}
		loading = false;
	}

	$effect(() => {
		const n = node;
		const p = urlPath ?? roots[0];
		if (n && p) load(n, p);
	});

	const crumbs = $derived.by(() => {
		if (!listing) return [];
		const root = roots.find((r) => listing.path === r || listing.path.startsWith(r + '/')) ?? '/';
		const rest = listing.path.slice(root.length).split('/').filter(Boolean);
		const out = [{ label: root, path: root }];
		let acc = root;
		for (const part of rest) {
			acc = `${acc}/${part}`;
			out.push({ label: part, path: acc });
		}
		return out;
	});

	const join = (dir, name) => `${dir.replace(/\/$/, '')}/${name}`;
	const isDir = (e) => e.kind === 'dir' || e.target_is_dir;

	async function openFile(e) {
		if (dirty && !confirm('Discard unsaved changes?')) return;
		const path = join(listing.path, e.name);
		if (e.size > EDIT_LIMIT) {
			open = { path, binary: true, size: e.size, reason: 'too big to edit here' };
			return;
		}
		try {
			const data = await files.read(node, path);
			const text = new TextDecoder('utf-8', { fatal: true }).decode(data);
			if (text.slice(0, 8000).includes('\u0000')) throw new Error('binary');
			open = { path, text, original: text, binary: false, size: e.size };
		} catch (err) {
			open = { path, binary: true, size: e.size, reason: err.message === 'binary' || err instanceof TypeError ? 'binary file' : err.message };
		}
	}

	async function save() {
		if (!open || open.binary) return;
		saving = true;
		try {
			await files.write(node, open.path, open.text);
			open.original = open.text;
			open.size = new Blob([open.text]).size;
			notice = { ok: true, text: `Saved ${open.path}` };
			load(node, listing.path);
		} catch (e) {
			notice = { ok: false, text: `Save failed: ${e.message}` };
		}
		saving = false;
	}

	function onKey(ev) {
		if ((ev.ctrlKey || ev.metaKey) && ev.key === 's' && open && !open.binary) {
			ev.preventDefault();
			save();
		}
	}

	async function submitForm() {
		const v = form.value.trim();
		if (!v || v.includes('/')) {
			notice = { ok: false, text: 'Use a plain name, without slashes.' };
			return;
		}
		try {
			if (form.kind === 'mkdir') await files.post(node, 'mkdir', { path: join(listing.path, v) });
			if (form.kind === 'newfile') await files.write(node, join(listing.path, v), '', true);
			if (form.kind === 'rename') await files.post(node, 'rename', { from: join(listing.path, form.target), to: join(listing.path, v) });
			notice = { ok: true, text: form.kind === 'rename' ? `Renamed to ${v}` : `Created ${v}` };
			form = null;
			load(node, listing.path);
		} catch (e) {
			notice = { ok: false, text: e.message };
		}
	}

	async function remove(e) {
		const path = join(listing.path, e.name);
		if (confirmDelete !== path) {
			confirmDelete = path;
			setTimeout(() => confirmDelete === path && (confirmDelete = null), 4000);
			return;
		}
		confirmDelete = null;
		try {
			await files.post(node, 'delete', { path });
			if (open?.path === path) open = null;
			notice = { ok: true, text: `Deleted ${e.name}` };
			load(node, listing.path);
		} catch (err) {
			notice = { ok: false, text: err.message };
		}
	}

	async function upload(ev) {
		const list = [...ev.target.files];
		ev.target.value = '';
		let ok = 0;
		for (const f of list) {
			try {
				await files.write(node, join(listing.path, f.name), f, true);
				ok++;
			} catch (e) {
				notice = { ok: false, text: `${f.name}: ${e.message}` };
			}
		}
		if (ok) notice = { ok: true, text: `Uploaded ${ok} file${ok > 1 ? 's' : ''}` };
		load(node, listing.path);
	}
</script>

<svelte:head><title>Cronos — Files</title></svelte:head>
<svelte:window onkeydown={onKey} />

<div class="top">
	<h1 class="ptitle" style="margin-right: auto">Files</h1>
	{#if nodes.length > 1}
		<div class="tabs" role="tablist" aria-label="Node">
			{#each nodes as n (n.name)}
				<button type="button" role="tab" aria-selected={n.name === node} class:on={n.name === node} onclick={() => goto(`/files?node=${n.name}`)}>
					<span class="dot" style="background: {nodeColor(n.name)}"></span>{n.name}
				</button>
			{/each}
		</div>
	{/if}
</div>

{#if !app.user}
	<div class="card msg">
		{app.discord ? 'Sign in with Discord to browse files.' : 'Files need Discord sign-in. Set DISCORD_CLIENT_ID, DISCORD_CLIENT_SECRET and OTHRYS_DISCORD_ALLOWED_IDS on the hub.'}
		{#if app.discord}<a class="btn primary" href="/auth/login">Sign in with Discord</a>{/if}
	</div>
{:else if !node}
	<div class="card msg">No node shares any folders. Set OTHRYS_FILE_ROOTS on the agent (e.g. /volume1/docker).</div>
{:else}
	<div class="toolbar">
		<div class="crumbs mono">
			<span style="color: {nodeColor(node)}">{node}</span>
			{#each crumbs as c, i (c.path)}
				<span class="dim">{i === 0 ? '›' : '/'}</span>
				<button type="button" class="crumb" onclick={() => go(c.path)}>{c.label}</button>
			{/each}
		</div>
		{#if roots.length > 1}
			<select aria-label="Shared folder" onchange={(e) => go(e.target.value)}>
				{#each roots as r (r)}<option value={r} selected={crumbs[0]?.path === r}>{r}</option>{/each}
			</select>
		{/if}
		<button type="button" class="btn" disabled={!listing?.parent} onclick={() => go(listing.parent)}>Up</button>
		<button type="button" class="btn" disabled={!listing} onclick={() => uploadInput.click()}>Upload</button>
		<button type="button" class="btn" disabled={!listing} onclick={() => (form = { kind: 'mkdir', value: '' })}>New folder</button>
		<button type="button" class="btn" disabled={!listing} onclick={() => (form = { kind: 'newfile', value: '' })}>New file</button>
		<input bind:this={uploadInput} type="file" multiple hidden onchange={upload} />
	</div>

	{#if notice}
		<div class="notice" class:bad={!notice.ok}>{notice.text}<button type="button" class="chip" onclick={() => (notice = null)}>close</button></div>
	{/if}
	{#if form}
		<form class="card inline" onsubmit={(e) => { e.preventDefault(); submitForm(); }}>
			<label for="fname">{form.kind === 'mkdir' ? 'Folder name' : form.kind === 'newfile' ? 'File name' : `Rename ${form.target} to`}</label>
			<!-- svelte-ignore a11y_autofocus -->
			<input id="fname" class="mono" bind:value={form.value} autofocus />
			<button class="btn primary" type="submit">{form.kind === 'rename' ? 'Rename' : 'Create'}</button>
			<button class="btn" type="button" onclick={() => (form = null)}>Cancel</button>
		</form>
	{/if}

	<div class="cols">
		<section class="card list">
			{#if error}
				<p class="err">{error}</p>
			{:else if !listing}
				<p class="dim" style="padding: 16px">{loading ? 'Loading…' : ''}</p>
			{:else}
				<div style="overflow-x: auto">
					<table class="t">
						<thead>
							<tr>
								<th scope="col" style="width: 44%">Name</th>
								<th scope="col" style="width: 12%">Size</th>
								<th scope="col" style="width: 18%">Modified</th>
								<th scope="col" style="width: 12%">Mode</th>
								<th scope="col" style="width: 14%"><span class="sr">Actions</span></th>
							</tr>
						</thead>
						<tbody>
							{#each listing.entries as e (e.name)}
								{@const path = join(listing.path, e.name)}
								<tr class:sel={open?.path === path}>
									<th scope="row">
										<button type="button" class="name" onclick={() => (isDir(e) ? go(path) : openFile(e))}>
											{#if isDir(e)}
												<svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true"><path d="M1.5 4h5l1.5 1.5h6.5v7.5h-13z" fill="none" stroke={nodeColor(node)} stroke-width="1.4" /></svg>
											{:else}
												<svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true"><path d="M3.5 1.5h6l3 3v10h-9z M9.5 1.5v3h3" fill="none" stroke="#98A3B3" stroke-width="1.4" /></svg>
											{/if}
											<span class="mono">{e.name}{e.kind === 'symlink' ? ' →' : ''}</span>
										</button>
									</th>
									<td class="mono muted">{isDir(e) ? '—' : bytes(e.size)}</td>
									<td class="muted">{date(e.mtime)}</td>
									<td class="mono dim">{mode(e.mode)}</td>
									<td>
										<div class="acts">
											{#if !isDir(e)}<a class="ib" href={files.downloadUrl(node, path)} aria-label={`Download ${e.name}`} title="Download">↓</a>{/if}
											<button type="button" class="ib" aria-label={`Rename ${e.name}`} title="Rename" onclick={() => (form = { kind: 'rename', value: e.name, target: e.name })}>✎</button>
											<button type="button" class="ib" class:danger={confirmDelete === path} aria-label={`Delete ${e.name}`} title={confirmDelete === path ? 'Click again to delete' : 'Delete'} onclick={() => remove(e)}>{confirmDelete === path ? '!' : '×'}</button>
										</div>
									</td>
								</tr>
							{:else}
								<tr><td colspan="5" class="dim">Empty folder.</td></tr>
							{/each}
						</tbody>
					</table>
				</div>
				<div class="foot">{listing.entries.filter(isDir).length} folders · {listing.entries.filter((e) => !isDir(e)).length} files</div>
			{/if}
		</section>

		{#if open}
			<section class="card editor">
				<div class="ehead">
					<span class="mono ename" title={open.path}>{open.path.split('/').pop()}</span>
					{#if dirty}<span class="pill">unsaved</span>{/if}
					<span class="dim" style="margin-left: auto; font-size: 12px">{bytes(open.size)}</span>
					<button type="button" class="chip" onclick={() => (dirty && !confirm('Discard unsaved changes?') ? null : (open = null))}>close</button>
				</div>
				{#if open.binary}
					<div class="bin">
						<p class="muted" style="margin: 0">Can't edit this here ({open.reason}).</p>
						<a class="btn" href={files.downloadUrl(node, open.path)}>Download</a>
					</div>
				{:else}
					<textarea class="mono" spellcheck="false" aria-label={`Contents of ${open.path}`} bind:value={open.text}></textarea>
					<div class="efoot">
						<span class="dim" style="font-size: 12px; margin-right: auto">Ctrl+S to save</span>
						<button type="button" class="btn" disabled={!dirty} onclick={() => (open.text = open.original)}>Revert</button>
						<button type="button" class="btn primary" disabled={!dirty || saving} onclick={save}>{saving ? 'Saving…' : 'Save'}</button>
					</div>
				{/if}
			</section>
		{/if}
	</div>
{/if}

<style>
	.top { display: flex; flex-wrap: wrap; gap: 12px; align-items: center; }
	.tabs { display: flex; padding: 4px; gap: 4px; border-radius: 11px; background: var(--panel); border: 1px solid var(--line); }
	.tabs button { display: flex; align-items: center; gap: 8px; height: 32px; padding: 0 14px; border-radius: 8px; border: 0; background: transparent; color: var(--muted); font: 500 13px Inter; cursor: pointer; }
	.tabs button.on { background: #222a36; color: #fff; }
	.msg { padding: 20px; display: flex; flex-direction: column; gap: 12px; align-items: flex-start; }
	.toolbar { display: flex; flex-wrap: wrap; gap: 8px; align-items: center; }
	.crumbs { flex: 1 1 320px; display: flex; align-items: center; gap: 6px; min-height: 38px; padding: 0 14px; border-radius: 10px; background: var(--panel); border: 1px solid var(--line); font-size: 13px; overflow-x: auto; white-space: nowrap; }
	.crumb { background: none; border: 0; padding: 0; color: var(--text); font: inherit; cursor: pointer; }
	.crumb:hover { color: #8cc8ff; }
	select { height: 34px; border-radius: 9px; background: var(--panel2); color: var(--text); border: 1px solid #2c3544; font: 13px var(--mono); padding: 0 8px; }
	.notice { display: flex; align-items: center; justify-content: space-between; gap: 10px; padding: 10px 14px; border-radius: 10px; background: #11241b; color: #7fe3b0; font-size: 13px; }
	.notice.bad { background: #2a1a1a; color: #ffb3b3; }
	.inline { display: flex; flex-wrap: wrap; align-items: center; gap: 10px; padding: 12px 14px; }
	.inline label { font-size: 13px; color: var(--muted); }
	.inline input { flex: 1 1 220px; height: 34px; padding: 0 10px; border-radius: 8px; background: var(--panel2); border: 1px solid var(--line); outline: 0; }
	.cols { display: flex; flex-wrap: wrap; gap: 16px; align-items: flex-start; }
	/* On a phone the table is wider than the card: it scrolls inside it, and never widens the page. */
	.list { position: relative; flex: 3 1 520px; min-width: 0; overflow: hidden; overflow-x: auto; }
	.err { margin: 0; padding: 16px; color: #ffb3b3; }
	.t { width: 100%; min-width: 560px; border-collapse: separate; border-spacing: 0; font-size: 13px; }
	.t thead th { font-weight: 500; color: var(--muted); text-align: left; padding: 10px 14px; border-bottom: 1px solid var(--line); font-size: 12px; }
	.t tbody th { text-align: left; font-weight: 400; }
	.t tbody th, .t td { padding: 6px 14px; border-bottom: 1px solid var(--line-soft); white-space: nowrap; }
	.t tbody tr:last-child th, .t tbody tr:last-child td { border-bottom: 0; }
	.t tr.sel { background: #1a2433; }
	.name { display: flex; align-items: center; gap: 10px; background: none; border: 0; padding: 4px 0; color: var(--text); font: inherit; cursor: pointer; text-align: left; }
	.name:hover { color: #8cc8ff; }
	.acts { display: flex; gap: 6px; justify-content: flex-end; }
	.ib { width: 28px; height: 28px; border-radius: 7px; border: 1px solid #2c3544; background: var(--panel2); color: #c9d1dc; cursor: pointer; display: inline-flex; align-items: center; justify-content: center; text-decoration: none; font-size: 14px; }
	.ib:hover { background: #222a36; color: #fff; }
	.ib.danger { border-color: #7a3030; color: #ffb3b3; }
	.foot { padding: 10px 14px; border-top: 1px solid var(--line); font-size: 12px; color: var(--muted); }
	.editor { flex: 2 1 420px; min-width: 0; display: flex; flex-direction: column; overflow: hidden; }
	.ehead, .efoot { display: flex; align-items: center; gap: 8px; padding: 10px 14px; }
	.ehead { border-bottom: 1px solid var(--line); }
	.efoot { border-top: 1px solid var(--line); }
	.ename { font-size: 13px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
	.pill { font-size: 11px; padding: 2px 8px; border-radius: 10px; background: #3a2a12; color: #f7c77a; }
	textarea { width: 100%; min-height: 520px; resize: vertical; border: 0; outline: 0; padding: 14px; background: #10151d; color: #c9d1dc; font-size: 12.5px; line-height: 1.6; tab-size: 2; white-space: pre; }
	.bin { padding: 16px; display: flex; flex-direction: column; gap: 12px; align-items: flex-start; }
	.sr { position: absolute; width: 1px; height: 1px; overflow: hidden; clip: rect(0 0 0 0); }
</style>
