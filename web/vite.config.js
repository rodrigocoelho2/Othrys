import { sveltekit } from '@sveltejs/kit/vite';
import adapter from '@sveltejs/adapter-static';
import { defineConfig } from 'vite';

export default defineConfig({
	plugins: [
		sveltekit({
			// SPA: o othrys-hub serve 200.html para qualquer caminho que não seja um ficheiro.
			adapter: adapter({ fallback: '200.html' }),
			// An open tab notices an update by itself (see +layout.svelte).
			version: { pollInterval: 5 * 60_000 }
		})
	],
	server: {
		// `npm run dev` fala com um hub a correr localmente.
		proxy: {
			'/api': 'http://127.0.0.1:7780',
			'/auth': 'http://127.0.0.1:7780'
		}
	}
});
