/** Tooltip that floats above everything (works inside scroll boxes): use:tip={'Restart'} */
let el;
export function tip(node, text) {
	let current = text;
	const show = () => {
		if (!current) return;
		el ??= Object.assign(document.createElement('div'), { className: 'othrys-tip', role: 'tooltip' });
		el.textContent = current;
		document.body.appendChild(el);
		const r = node.getBoundingClientRect();
		const w = el.offsetWidth;
		const left = Math.min(Math.max(8, r.left + r.width / 2 - w / 2), innerWidth - w - 8);
		const above = r.top - el.offsetHeight - 8;
		el.style.left = `${left}px`;
		el.style.top = `${above > 8 ? above : r.bottom + 8}px`;
	};
	const hide = () => el?.remove();
	node.addEventListener('mouseenter', show);
	node.addEventListener('mouseleave', hide);
	node.addEventListener('focus', show);
	node.addEventListener('blur', hide);
	node.addEventListener('click', () => requestAnimationFrame(() => node.matches(':hover') && show()));
	return {
		update(t) {
			current = t;
			if (el?.isConnected && node.matches(':hover, :focus')) show();
		},
		destroy() {
			hide();
			node.removeEventListener('mouseenter', show);
			node.removeEventListener('mouseleave', hide);
			node.removeEventListener('focus', show);
			node.removeEventListener('blur', hide);
		}
	};
}
