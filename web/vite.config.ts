import { defineConfig, loadEnv } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import tailwindcss from '@tailwindcss/vite';


export default defineConfig(({ mode }) => {
  const env = loadEnv(mode, '.', '');
  return {
    plugins: [tailwindcss(), svelte()],
    server: {
      proxy: { '/api': env.SORTTEST_API || 'http://127.0.0.1:3000' },
    },
  };
});
