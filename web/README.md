# sortlab-web

Фронтенд до axum-сервера: Svelte 5 + TypeScript + Tailwind 4 + ECharts, пакетний менеджер bun.

```bash
bun install
bun run dev        # http://localhost:5173, запити /api проксуються на 127.0.0.1:3000
bun run check      # svelte-check (типи)
bun run build      # статична збірка в dist/
```

Інша адреса сервера: `SORTLAB_API=http://host:port bun run dev`.
Якщо фронтенд лежить на іншому origin, задайте `VITE_API_BASE` (сервер дозволяє CORS).

## Структура

- `src/App.svelte` — увесь інтерфейс: вкладки «Експеримент», «Один запуск», «JSON проти бінарного».
- `src/lib.ts` — типи й клієнт API, форматування, пресети та sweep-и профілів,
  групування результатів, Svelte-action `chart` для ECharts.
