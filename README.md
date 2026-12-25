# sorttest

## Передумови та середовище

- **Rust** — встановлюється через [rustup](https://www.rust-lang.org/tools/install). Специфікація тулчейну (`nightly` із компонентами `rustfmt` та `clippy`) зафіксована у `rust-toolchain.toml`.
- **Bun** — середовище виконання та інструментарій фронтенду ([документація зі встановлення](https://bun.sh/docs/installation)).

### Linux (Bash / Zsh)

```bash
# Встановлення Rust (за відсутності)
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh

# Встановлення Bun (за відсутності)
curl -fsSL https://bun.sh/install | bash

# Оновлення PATH у поточній сесії (або перезапустіть термінал)
source ~/.bashrc
```

### Windows (PowerShell)

```powershell
# Встановлення Rust через winget (або завантажте rustup-init.exe з https://rustup.rs)
winget install Rustlang.Rustup

# Встановлення Bun
powershell -c "irm bun.sh/install.ps1 | iex"
```

Після встановлення **обов'язково перезапустіть термінал**, щоб оновити змінну `PATH`.

> **Примітка для Windows:** компіляція Rust може вимагати [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) (компонент *Desktop development with C++*).

### Тулчейн проєкту (однаково для обох ОС)

Якщо `cargo` вже в `PATH`, `rustup` підтягне потрібну версію автоматично за `rust-toolchain.toml` при першому запуску. За потреби встановіть тулчейн явно:

```bash
rustup toolchain install nightly --component rustfmt --component clippy
```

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

### Перевірка стану бекенда

- **Linux:**
  ```bash
  curl http://127.0.0.1:3000/api/health
  ```
- **Windows (PowerShell):**
  ```powershell
  curl.exe http://127.0.0.1:3000/api/health
  # або: Invoke-RestMethod http://127.0.0.1:3000/api/health
  ```

## Змінні середовища

| Змінна | Контекст | Значення за замовчуванням | Призначення |
|---|---|---|---|
| `SORTTEST_ADDR` | сервер | `127.0.0.1:3000` | IP-адреса та порт прослуховування |
| `SORTTEST_RUNS_DIR` | сервер | `runs` | директорія збереження артефактів запусків |
| `SORTTEST_API` | `bun run dev` | `http://127.0.0.1:3000` | цільова адреса бекенда для dev-проксі |

Приклад перевизначення під час запуску:

- **Linux:** `SORTTEST_ADDR=127.0.0.1:4000 cargo run --release`
- **Windows (PowerShell):** `$env:SORTTEST_ADDR="127.0.0.1:4000"; cargo run --release`
