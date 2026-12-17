# sorttest

## Передумови та середовище

- **Rust** — встановлюється через [rustup](https://www.rust-lang.org/tools/install). Специфікація тулчейну (`nightly` із компонентами `rustfmt` та `clippy`) зафіксована у `rust-toolchain.toml`.
- **Bun** — середовище виконання та інструментарій фронтенду ([документація зі встановлення](https://bun.sh/docs/installation)).

```bash
# Встановлення Rust (за відсутності)
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh

# Явне встановлення тулчейну проєкту (якщо cargo відсутній у PATH;
# в іншому разі rustup виконає це автоматично за rust-toolchain.toml при першому виклику)
rustup toolchain install nightly --component rustfmt --component clippy

# Встановлення Bun (за відсутності)
curl -fsSL https://bun.sh/install | bash
```

Після встановлення перезапустіть сесію термінала або виконайте `source ~/.bashrc`, щоб оновити змінну `PATH`.

## Запуск

Бекенд (бенчмаркінг і коректні заміри продуктивності проводяться виключно в режимі `--release`):

```bash
cargo run --release          # http://127.0.0.1:3000
```

Фронтенд (в окремому терміналі) буде запущено за адресою `http://localhost:5173` (порт 5173), а запити з префіксом `/api` проксуватимуться на бекенд `127.0.0.1:3000`:

```bash
cd web
bun install
bun run dev
```

Перевірка стану бекенда: `curl http://127.0.0.1:3000/api/health`

## Змінні середовища

| Змінна | Контекст | Значення за замовчуванням | Призначення |
|---|---|---|---|
| `SORTTEST_ADDR` | сервер | `127.0.0.1:3000` | IP-адреса та порт прослуховування |
| `SORTTEST_RUNS_DIR` | сервер | `runs` | директорія збереження артефактів запусків |
| `SORTTEST_API` | `bun run dev` | `http://127.0.0.1:3000` | цільова адреса бекенда для dev-проксі |
