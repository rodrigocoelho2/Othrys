<script>
	import { untrack } from 'svelte';
	import Icon from '#lib/Icon.svelte';

	/** Add / edit a service or link. `value` is the starting data; onsave gets the cleaned object. */
	let { value, nodes = [], groups = [], onsave, oncancel, busy = false } = $props();
	let f = $state({ kind: 'service', name: '', url: '', node: '', group: '', icon: '', description: '', check_url: '', ...untrack(() => value) });
	const preview = $derived(f.icon?.trim() || '');
	const auto = $derived(value?.autoIcon ?? '');
</script>

<form
	class="card form"
	onsubmit={(e) => {
		e.preventDefault();
		// Empty icon on a discovered service keeps the guess it had (from the container image).
		onsave({ ...f, autoIcon: undefined, icon: f.icon?.trim() || value?.autoIcon || null, node: f.node || null, group: f.group?.trim() || null, description: f.description?.trim() || null });
	}}
>
	<div class="row">
		<div class="seg" role="radiogroup" aria-label="Type">
			<label class:on={f.kind === 'service'}><input type="radio" bind:group={f.kind} value="service" />Service</label>
			<label class:on={f.kind === 'link'}><input type="radio" bind:group={f.kind} value="link" />Link</label>
		</div>
		<span class="dim" style="font-size: 12px">{f.container ? `Follows the ${f.container} containers` : f.kind === 'service' ? 'Checked every 30 s' : 'Just a shortcut, never checked'}</span>
	</div>
	<div class="grid">
		<label>Name<input required maxlength="100" bind:value={f.name} placeholder="Jellyfin" /></label>
		<label>URL<input required={!f.container} class="mono" bind:value={f.url} placeholder={f.container ? 'none (no web page)' : 'http://192.168.1.179:8096'} /></label>
		<label>Description<input maxlength="80" bind:value={f.description} placeholder="Movies & shows" /></label>
		<label>Section<input list="othrys-groups" bind:value={f.group} placeholder="media" /></label>
		<label>Node
			<select bind:value={f.node}>
				<option value="">auto (from URL)</option>
				{#each nodes as n (n)}<option value={n}>{n}</option>{/each}
			</select>
		</label>
		<label class="wide">Icon
			<span class="iconrow">
				<Icon ref={preview || auto} name={f.name} size={30} />
				<input class="mono" bind:value={f.icon} placeholder={auto ? `auto (${auto.slice(5)})` : 'di:jellyfin · sh:… · si:… · https://…'} />
			</span>
			<span class="dim hint">di: dashboard-icons · sh: selfh.st · si: simple-icons · or an image URL. Empty = guess from the name.</span>
		</label>
		{#if f.kind === 'service'}
			<label class="wide">Check URL <span class="dim">(optional, if the page above doesn't answer a plain GET)</span><input class="mono" bind:value={f.check_url} /></label>
		{/if}
	</div>
	<datalist id="othrys-groups">{#each groups as g (g)}<option value={g}></option>{/each}</datalist>
	<div class="row end">
		<button type="button" class="btn" onclick={oncancel}>Cancel</button>
		<button type="submit" class="btn primary" disabled={busy}>Save</button>
	</div>
</form>

<style>
	.form { padding: 16px; display: flex; flex-direction: column; gap: 14px; background: var(--panel2); }
	.row { display: flex; align-items: center; gap: 12px; flex-wrap: wrap; }
	.row.end { justify-content: flex-end; }
	.grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(220px, 1fr)); gap: 12px; }
	label { display: flex; flex-direction: column; gap: 6px; font-size: 12px; color: var(--muted); }
	.wide { grid-column: 1 / -1; }
	input, select { height: 36px; padding: 0 10px; border-radius: 8px; background: var(--bg); border: 1px solid var(--line); color: var(--text); font: 13px Inter, sans-serif; outline: 0; }
	input.mono { font-family: var(--mono); font-size: 12.5px; }
	input:focus, select:focus { border-color: #3a4558; }
	.iconrow { display: flex; align-items: center; gap: 10px; }
	.iconrow input { flex: 1; }
	.hint { font-size: 11px; }
	.seg { display: flex; padding: 3px; gap: 3px; border-radius: 9px; background: var(--bg); border: 1px solid var(--line); }
	.seg label { flex-direction: row; padding: 5px 12px; border-radius: 6px; cursor: pointer; color: var(--muted); font-size: 13px; }
	.seg label.on { background: #222a36; color: var(--text); }
	.seg input { position: absolute; opacity: 0; width: 1px; height: 1px; }
</style>
