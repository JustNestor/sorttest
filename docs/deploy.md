# Розгортання і використання

## Вимоги

- Rust (версію зафіксовано в `rust-toolchain.toml`; `rustup` підтягне її автоматично).
- Linux, macOS або Windows. Інформація про CPU в результатах читається з `/proc/cpuinfo`
  (лише Linux); на інших системах поле `cpu_model` буде `null`.

## Запуск

```bash
cargo run --release
```

Змінні середовища:

| Змінна | За замовчуванням | Призначення |
|---|---|---|
| `SORTTEST_ADDR` | `127.0.0.1:3000` | адреса і порт |
| `SORTTEST_RUNS_DIR` | `runs` | куди зберігати результати експериментів |
| `RUST_LOG` | `sorttest=info,tower_http=info` | рівень логів |

**Офіційні заміри — лише зі збіркою `--release`.** У debug-збірці сервер попереджає про це при
старті, а в `results.json` поле `machine.build` матиме значення `debug`.

## Фронтенд

```bash
cd web
bun install
bun run dev      # http://localhost:5173, /api проксується на 127.0.0.1:3000
```

Спочатку запустіть сервер (`cargo run --release`), потім фронтенд. Статична збірка: `bun run build`
(результат у `web/dist/`).

## Перевірка роботи

```bash
curl http://127.0.0.1:3000/api/health
curl http://127.0.0.1:3000/api/algorithms

# ознаки згенерованих даних
curl -X POST http://127.0.0.1:3000/api/data/features \
  -H 'Content-Type: application/json' \
  -d '{"elem":"u32","n":10000,"cardinality":10,"seed":1}'

# один запуск
curl -X POST http://127.0.0.1:3000/api/sort \
  -H 'Content-Type: application/json' \
  -d '{"algorithm":"merge","spec":{"elem":"u32","n":100000,"seed":7},"repeats":5}'

# експеримент
curl -X POST http://127.0.0.1:3000/api/experiments \
  -H 'Content-Type: application/json' -d @plan.json
curl http://127.0.0.1:3000/api/experiments/<id>
curl http://127.0.0.1:3000/api/experiments/<id>/results.csv -o results.csv
```

## Тести

```bash
cargo test            # юніт-тести і інтеграційні тести API
cargo clippy --all-targets
cargo fmt --check
```

Golden-тест `golden_projection` при першому запуску створює `tests/golden/small_plan.json`.
Файл слід закомітити. Після навмисної зміни поведінки (алгоритмів, генератора) оновити його:
`UPDATE_GOLDEN=1 cargo test golden`.

Тести запускаються в debug-збірці, тому їхні часи нічого не означають; перевіряється
коректність, а не швидкість.

## Умови для чесних замірів

Ці параметри слід зафіксувати в розділі про методику:

- збірка `--release` (`lto = true`, `codegen-units = 1`);
- під час експерименту на машині не виконується інших важких задач; сервер сам не допускає
  паралельних замірів (`409`);
- режим `performance` для CPU governor і вимкнений turbo boost (Linux:
  `cpupower frequency-set -g performance`);
- модель CPU, ОЗУ, ОС, версія Rust — частково записуються в `machine` автоматично;
- однакові `seed` і специфікації для всіх алгоритмів (це гарантує сервер).
