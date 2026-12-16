# Протокол HTTP API

Базова адреса за замовчуванням: `http://127.0.0.1:3000`. Усі відповіді з помилками мають
однакову форму (див. «Помилки»). CORS дозволено для всіх джерел (локальна розробка клієнта).

## Ендпоінти

| Метод | Шлях | Призначення |
|---|---|---|
| GET | `/api/health` | Перевірка живості і версії |
| GET | `/api/algorithms` | Алгоритми та їхні властивості |
| POST | `/api/data/features` | Специфікація → ознаки згенерованих даних |
| POST | `/api/sort` | Один запуск алгоритму (JSON або бінарний формат) |
| POST | `/api/experiments` | План експерименту → `202 Accepted` |
| GET | `/api/experiments/{id}` | Статус і прогрес |
| GET | `/api/experiments/{id}/results` | Результати (JSON) |
| GET | `/api/experiments/{id}/results.csv` | Результати (CSV) |
| DELETE | `/api/experiments/{id}` | Скасувати активну задачу або прибрати завершену |
| POST | `/api/transport/bench` | JSON проти бінарного формату на одному наборі |

### Ексклюзивність

`/api/data/features`, `/api/sort`, `/api/transport/bench` та виконання експерименту
взаємовиключні: якщо вже виконується одна з цих операцій, інші повертають `409 Conflict`.
Це потрібно, щоб паралельні задачі не спотворювали заміри часу.

### GET `/api/health`

```json
{ "status": "ok", "version": "0.1.0" }
```

### GET `/api/algorithms`

```json
[
  { "name": "insertion", "stable": true, "extra_memory": "O(1)", "counts_moves": true, "max_n": 50000 },
  { "name": "std_unstable", "stable": false, "extra_memory": "O(log n)", "counts_moves": false, "max_n": null }
]
```

Імена алгоритмів: `insertion`, `merge`, `quick`, `heap`, `radix`, `std_unstable`, `std_stable`. Для `radix` порівнянь немає (`comparisons: 0`) — це не-компараторне сортування.
Для `std_*` переміщення не рахуються (`counts_moves: false`).

### POST `/api/data/features`

Тіло — специфікація даних (див. `experiment-spec.md`). Відповідь:

```json
{
  "spec": { "elem": "u32", "n": 1000, "segments": [...], "cardinality": 10,
            "perturbation_ratio": 0.01, "seed": 42 },
  "features": { "n": 1000, "distinct": 10, "distinct_ratio": 0.01, "runs": 480,
                "sorted_pair_ratio": 0.52, "inversions": 245120, "inversion_ratio": 0.49 }
}
```

### POST `/api/sort`

**JSON-запит** (`Content-Type: application/json`). Рівно одне з `spec` та `keys`:

```json
{
  "algorithm": "merge",
  "spec": { "elem": "u32", "n": 100000, "seed": 7 },
  "repeats": 15, "warmup": 3, "return_keys": false
}
```

`keys` — масив `u32` (набір типу `u32`). `return_keys: true` повертає відсортовані ключі
(лише для `n <= 1 000 000`).

**Бінарний запит** (`Content-Type: application/octet-stream`): тіло — кадр (див. нижче),
параметри в query: `?algorithm=merge&repeats=5&warmup=1`.

**Відповідь.** За замовчуванням JSON:

```json
{
  "algorithm": "merge", "elem": "u32", "n": 100000,
  "features": { "...": "..." },
  "result": {
    "algorithm": "merge", "skipped": null,
    "time_ns": { "count": 15, "median": 5120000.0, "q1": 5100000.0, "q3": 5200000.0,
                 "iqr": 100000.0, "min": 5050000.0, "max": 5400000.0,
                 "ci_low": 5110000.0, "ci_high": 5180000.0 },
    "ns_per_elem": 51.2, "samples_ns": [ "..." ],
    "comparisons": 1536000, "comparisons_norm": 0.924, "moves": 1800000,
    "speedup": null, "speedup_ci": null
  },
  "sorted_keys": [ "... лише при return_keys ..." ]
}
```

З заголовком `Accept: application/octet-stream` відповідь — кадр із відсортованими даними,
а метрики в заголовках: `x-sortlab-algorithm`, `x-sortlab-n`, `x-sortlab-median-ns`,
`x-sortlab-comparisons`.

Час у `time_ns` — це лише сортування (без клонування масиву, серіалізації і мережі).

### POST `/api/experiments`

```json
{
  "algorithms": ["merge", "quick", "heap", "std_unstable"],
  "repeats": 15, "warmup": 3, "baseline": "std_unstable",
  "profiles": [
    { "label": "random", "spec": { "elem": "u32", "n": 100000, "seed": 1 } },
    { "label": "dups-10", "spec": { "elem": "u32", "n": 100000, "seed": 1, "cardinality": 10 } }
  ]
}
```

`algorithms` за замовчуванням — усі сім. Відповідь `202 Accepted` із заголовком
`Location: /api/experiments/{id}`:

```json
{ "id": "19b2c0e1a3f-1", "state": "queued", "total": 2,
  "status_url": "/api/experiments/19b2c0e1a3f-1",
  "results_url": "/api/experiments/19b2c0e1a3f-1/results" }
```

### GET `/api/experiments/{id}`

```json
{ "id": "19b2c0e1a3f-1", "state": "running", "done": 1, "total": 2,
  "cancel_requested": false, "error": null,
  "started_unix_ms": 1765800000000, "finished_unix_ms": null }
```

Стани: `queued`, `running`, `done`, `failed`, `cancelled`.

### GET `/api/experiments/{id}/results`

Доступний, коли задача не активна (інакше `409`). Для `cancelled` і `failed` повертаються
клітинки, виміряні до зупинки. Містить `plan`, `machine` (ОС, архітектура, CPU, тип збірки
`debug`/`release`), `server_version`, часові мітки та `cells`. Кожна клітинка: `label`, `spec`,
`features`, `baseline`, `results` (по одному запису на алгоритм), `verdict`.

`verdict`: `{"outcome": "winner", "algorithms": ["merge"]}` або
`{"outcome": "tie", "algorithms": ["quick", "std_unstable"]}`.

### GET `/api/experiments/{id}/results.csv`

Один рядок на пару (клітинка, алгоритм). Колонки: `cell, label, elem, n, seed, cardinality,
perturbation_ratio, segments, distinct_ratio, runs, sorted_pair_ratio, inversion_ratio,
algorithm, skipped, median_ns, ci_low_ns, ci_high_ns, iqr_ns, ns_per_elem, comparisons,
comparisons_norm, moves, speedup, speedup_ci_low, speedup_ci_high, verdict`.

### DELETE `/api/experiments/{id}`

- задача активна → `202 Accepted`, `{"id": "...", "state": "cancelling"}`; зупинка відбувається
  між клітинками;
- задача завершена → `204 No Content`, запис видаляється з пам'яті (файли в `runs/` лишаються).

### POST `/api/transport/bench`

```json
{ "spec": { "elem": "record128", "n": 100000, "seed": 3 }, "repeats": 10, "algorithm": "std_unstable" }
```

Відповідь: розмір і медіанний час кодування/декодування для JSON і бінарного формату, відношення
розмірів та медіанний час сортування для порівняння. Мережевий час сервер не вимірює, його має
міряти клієнт. Обмеження: набір не більший за 32 МіБ у пам'яті, `repeats <= 50`.

## Бінарний формат

Кадр = заголовок 16 байт + дані. Усі числа — little-endian.

| Зміщення | Розмір | Поле |
|---|---|---|
| 0 | 3 | магічні байти `SLB` |
| 3 | 1 | версія формату (`1`) |
| 4 | 1 | код типу: `0` = u32, `1` = pair, `2` = record128 |
| 5 | 3 | зарезервовано, нулі |
| 8 | 8 | n (u64) |

Далі рівно n елементів: `u32` — 4 байти; `pair` — `u32 key` + `u64 aux` = 12 байт;
`record128` — `u32 key` + 124 байти payload = 128 байт. Довжина тіла має точно збігатися
з `16 + n · розмір_елемента`.

## Помилки

Тіло: `{"code": "...", "message": "...", "request_id": "req-00002a"}`. Для `500`
`request_id` також записується в лог сервера.

| Статус | `code` | Коли |
|---|---|---|
| 400 | `bad_request` | некоректний JSON чи специфікація (сума часток ≠ 1, невідомий алгоритм/тип, невідоме поле, пошкоджений кадр) |
| 404 | `not_found` | невідомий маршрут або експеримент |
| 409 | `conflict` | сервер зайнятий; результати активного експерименту |
| 413 | `payload_too_large` | тіло більше за 64 МіБ |
| 415 | `unsupported_media_type` | `Content-Type` для `/api/sort` не JSON і не octet-stream |
| 422 | `unprocessable` | коректно за формою, але нереалізовно (кардинальність > n, n понад ліміт, insertion на n > 50 000) |
| 500 | `internal` | внутрішня помилка, зокрема алгоритм повернув некоректний порядок |

## Ліміти

| Параметр | Значення |
|---|---|
| Максимальний `n` | 20 000 000 |
| Розмір набору в пам'яті | до 512 МіБ |
| Тіло запиту | 64 МіБ |
| Профілів в експерименті | 2000 |
| `repeats` / `warmup` | 1..=200 / 0..=20 |
| `max_n` для insertion | 50 000 |
