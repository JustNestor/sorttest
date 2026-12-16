import { defineConfig, loadEnv } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import tailwindcss from '@tailwindcss/vite';

// У dev-режимі запити /api проксуються на axum-сервер.
// Інша адреса: SORTLAB_API=http://host:port у .env або в середовищі.
export default defineConfig(({ mode }) => {
  const env = loadEnv(mode, '.', '');
  return {
    plugins: [tailwindcss(), svelte()],
    server: {
      proxy: { '/api': env.SORTLAB_API || 'http://127.0.0.1:3000' },
    },
  };
});
