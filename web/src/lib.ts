// lib.ts: усі утиліти фронтенду в одному файлі.
// Розділи: типи і клієнт API · форматування · специфікація і sweep-и · групування результатів · графіки.

import * as echarts from 'echarts/core';
import type { EChartsCoreOption } from 'echarts/core';
import { BarChart, BoxplotChart, HeatmapChart, LineChart } from 'echarts/charts';
import {
  GridComponent,
  LegendComponent,
  TooltipComponent,
  VisualMapComponent,
} from 'echarts/components';
import { CanvasRenderer } from 'echarts/renderers';

echarts.use([
  BarChart,
  BoxplotChart,
  HeatmapChart,
  LineChart,
  GridComponent,
  LegendComponent,
  TooltipComponent,
  VisualMapComponent,
  CanvasRenderer,
]);

// ═══════════════════════════ типи і клієнт API ═══════════════════════════
// Типізований клієнт до axum-сервера. Типи дзеркалять DTO з src/api.rs.

const BASE: string = import.meta.env.VITE_API_BASE ?? '';

// ───────────────────────────── типи ─────────────────────────────

export type Algo = 'insertion' | 'merge' | 'quick' | 'heap' | 'std_unstable' | 'std_stable';
export type ElemType = 'u32' | 'pair' | 'record128';
export type Pattern = 'random' | 'sorted' | 'reversed' | 'nearly_sorted';
export type JobState = 'queued' | 'running' | 'done' | 'failed' | 'cancelled';

export const JOB_STATE_LABEL: Record<JobState, string> = {
  queued: 'у черзі',
  running: 'виконується',
  done: 'готово',
  failed: 'помилка',
  cancelled: 'скасовано',
};

export const ALL_ALGOS: Algo[] = ['insertion', 'merge', 'quick', 'heap', 'std_unstable', 'std_stable'];

export const ALGO_LABEL: Record<Algo, string> = {
  insertion: 'insertion',
  merge: 'merge',
  quick: 'quick',
  heap: 'heap',
  std_unstable: 'sort_unstable (pdq)',
  std_stable: 'sort (stable)',
};

export const ALGO_SHORT: Record<Algo, string> = {
  insertion: 'ins',
  merge: 'merge',
  quick: 'quick',
  heap: 'heap',
  std_unstable: 'pdq',
  std_stable: 'std',
};

export const ALGO_COLOR: Record<Algo, string> = {
  insertion: '#9ca3af',
  merge: '#3b82f6',
  quick: '#ef4444',
  heap: '#a855f7',
  std_unstable: '#10b981',
  std_stable: '#f59e0b',
};

/** Сегмент у запиті і у відповіді. */
export interface Segment {
  pattern: Pattern;
  fraction: number;
  run_length?: number | null;
}

/** Специфікація даних у запиті (поля з сервера за замовчуванням можна пропускати). */
export interface DataSpec {
  elem: ElemType;
  n: number;
  segments?: Segment[];
  cardinality?: number | null;
  perturbation_ratio?: number;
  seed?: number;
}

/** Специфікація у відповіді сервера (усі поля заповнені). */
export interface ResolvedSpec {
  elem: ElemType;
  n: number;
  segments: Segment[];
  cardinality: number | null;
  perturbation_ratio: number;
  seed: number;
}

export interface DataFeatures {
  n: number;
  distinct: number;
  distinct_ratio: number;
  runs: number;
  sorted_pair_ratio: number;
  inversions: number;
  inversion_ratio: number;
}

export interface Summary {
  count: number;
  median: number;
  q1: number;
  q3: number;
  iqr: number;
  min: number;
  max: number;
  ci_low: number;
  ci_high: number;
}

export interface AlgoResult {
  algorithm: Algo;
  skipped: string | null;
  time_ns: Summary | null;
  ns_per_elem: number | null;
  samples_ns: number[];
  comparisons: number | null;
  comparisons_norm: number | null;
  moves: number | null;
  speedup: number | null;
  speedup_ci: [number, number] | null;
}

export interface Verdict {
  outcome: 'winner' | 'tie';
  algorithms: Algo[];
}

export interface CellResult {
  index: number;
  label: string;
  spec: ResolvedSpec;
  features: DataFeatures;
  baseline: Algo;
  results: AlgoResult[];
  verdict: Verdict | null;
}

export interface MachineInfo {
  os: string;
  arch: string;
  logical_cpus: number;
  cpu_model: string | null;
  build: 'debug' | 'release';
}

export interface ExperimentResults {
  id: string;
  state: JobState;
  error: string | null;
  server_version: string;
  machine: MachineInfo;
  started_unix_ms: number | null;
  finished_unix_ms: number | null;
  plan: {
    profiles: { label: string; spec: ResolvedSpec }[];
    algorithms: Algo[];
    opts: { repeats: number; warmup: number; baseline: Algo };
  };
  cells: CellResult[];
}

export interface JobStatus {
  id: string;
  state: JobState;
  done: number;
  total: number;
  cancel_requested: boolean;
  error: string | null;
  started_unix_ms: number | null;
  finished_unix_ms: number | null;
}

export interface ProfileReq {
  label?: string;
  spec: DataSpec;
}

export interface PlanReq {
  profiles: ProfileReq[];
  algorithms?: Algo[];
  repeats?: number;
  warmup?: number;
  baseline?: Algo;
}

export interface CreatedExperiment {
  id: string;
  state: string;
  total: number;
  status_url: string;
  results_url: string;
}

export interface SortReq {
  algorithm: Algo;
  spec: DataSpec;
  repeats?: number;
  warmup?: number;
}

export interface SortResponse {
  algorithm: Algo;
  elem: ElemType;
  n: number;
  features: DataFeatures;
  result: AlgoResult;
}

export interface TransportReq {
  spec: DataSpec;
  repeats?: number;
  algorithm?: Algo;
}

export interface FormatStats {
  bytes: number;
  bytes_per_elem: number;
  encode_ns_median: number;
  decode_ns_median: number;
}

export interface TransportResponse {
  elem: ElemType;
  n: number;
  repeats: number;
  json: FormatStats;
  binary: FormatStats;
  size_ratio_json_over_binary: number;
  sort_algorithm: Algo;
  sort_median_ns: number | null;
}

export interface AlgorithmInfo {
  name: Algo;
  stable: boolean;
  extra_memory: string;
  counts_moves: boolean;
  max_n: number | null;
}

// ───────────────────────────── запити ─────────────────────────────

export class ApiError extends Error {
  constructor(
    public status: number,
    public code: string,
    message: string,
    public requestId?: string,
  ) {
    super(message);
  }
}

export function errorMessage(e: unknown): string {
  if (e instanceof ApiError) {
    const tail = [String(e.status), e.code, e.requestId].filter(Boolean).join(', ');
    return `${e.message} (${tail})`;
  }
  if (e instanceof TypeError) return 'Сервер недоступний. Перевірте, що axum запущено.';
  return e instanceof Error ? e.message : String(e);
}

async function request<T>(method: string, path: string, body?: unknown): Promise<T> {
  const res = await fetch(BASE + path, {
    method,
    headers: body !== undefined ? { 'Content-Type': 'application/json' } : undefined,
    body: body !== undefined ? JSON.stringify(body) : undefined,
  });
  if (!res.ok) {
    let code = 'error';
    let message = res.statusText || `HTTP ${res.status}`;
    let requestId: string | undefined;
    try {
      const j = await res.json();
      code = j.code ?? code;
      message = j.message ?? message;
      requestId = j.request_id;
    } catch {
      // тіло не JSON — лишаємо statusText
    }
    throw new ApiError(res.status, code, message, requestId);
  }
  if (res.status === 204) return undefined as T;
  return (await res.json()) as T;
}

export const api = {
  health: () => request<{ status: string; version: string }>('GET', '/api/health'),
  algorithms: () => request<AlgorithmInfo[]>('GET', '/api/algorithms'),
  features: (spec: DataSpec) =>
    request<{ spec: ResolvedSpec; features: DataFeatures }>('POST', '/api/data/features', spec),
  sort: (req: SortReq) => request<SortResponse>('POST', '/api/sort', req),
  createExperiment: (plan: PlanReq) =>
    request<CreatedExperiment>('POST', '/api/experiments', plan),
  experimentStatus: (id: string) => request<JobStatus>('GET', `/api/experiments/${id}`),
  experimentResults: (id: string) =>
    request<ExperimentResults>('GET', `/api/experiments/${id}/results`),
  cancelExperiment: (id: string) => request<unknown>('DELETE', `/api/experiments/${id}`),
  transport: (req: TransportReq) => request<TransportResponse>('POST', '/api/transport/bench', req),
};

export const csvUrl = (id: string) => `${BASE}/api/experiments/${id}/results.csv`;
export const jsonUrl = (id: string) => `${BASE}/api/experiments/${id}/results`;
export const isActive = (s: JobState) => s === 'queued' || s === 'running';

// ═══════════════════════════ форматування ═══════════════════════════
// Форматування чисел для таблиць і підказок.

export function fmtNs(ns: number | null | undefined): string {
  if (ns == null || !Number.isFinite(ns)) return '—';
  const a = Math.abs(ns);
  if (a < 1e3) return `${ns.toFixed(a < 10 ? 1 : 0)} нс`;
  if (a < 1e6) return `${(ns / 1e3).toFixed(2)} мкс`;
  if (a < 1e9) return `${(ns / 1e6).toFixed(2)} мс`;
  return `${(ns / 1e9).toFixed(2)} с`;
}

export function fmtInt(n: number | null | undefined): string {
  if (n == null || !Number.isFinite(n)) return '—';
  return Math.round(n).toLocaleString('uk-UA');
}

export function fmtNum(n: number | null | undefined, digits = 3): string {
  if (n == null || !Number.isFinite(n)) return '—';
  return n.toLocaleString('uk-UA', { maximumFractionDigits: digits });
}

export function fmtPct(ratio: number | null | undefined, digits = 1): string {
  if (ratio == null || !Number.isFinite(ratio)) return '—';
  return `${(ratio * 100).toFixed(digits)}%`;
}

export function fmtBytes(b: number): string {
  if (b < 1024) return `${b} Б`;
  if (b < 1024 ** 2) return `${(b / 1024).toFixed(1)} КіБ`;
  if (b < 1024 ** 3) return `${(b / 1024 ** 2).toFixed(1)} МіБ`;
  return `${(b / 1024 ** 3).toFixed(2)} ГіБ`;
}

export const sleep = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

// ═══════════════════════════ специфікація даних і sweep-и ═══════════════════════════
// Чернетка специфікації даних для форм, пресети та побудова sweep-ів профілів.


export const PATTERN_LABEL: Record<Pattern, string> = {
  random: 'випадковий',
  sorted: 'відсортований',
  reversed: 'зворотний',
  nearly_sorted: 'майже відсортований',
};

export const ELEM_LABEL: Record<ElemType, string> = {
  u32: 'u32',
  pair: '(u32, u64)',
  record128: 'Record128 (128 Б)',
};

export const MAX_N = 20_000_000;
export const MAX_PROFILES = 2000;

export const usesRuns = (p: Pattern) => p === 'sorted' || p === 'reversed';

// ───────────────────────────── чернетка ─────────────────────────────

export interface SegmentDraft {
  pattern: Pattern;
  percent: number;
  runLength: number | null;
}

export interface SpecDraft {
  elem: ElemType;
  n: number;
  segments: SegmentDraft[];
  useCardinality: boolean;
  cardinality: number;
  perturbationPercent: number;
  seed: number;
}

export function defaultDraft(): SpecDraft {
  return {
    elem: 'u32',
    n: 100_000,
    segments: [{ pattern: 'random', percent: 100, runLength: null }],
    useCardinality: false,
    cardinality: 1000,
    perturbationPercent: 1,
    seed: 42,
  };
}

export function draftToSpec(d: SpecDraft): DataSpec {
  const spec: DataSpec = {
    elem: d.elem,
    n: Math.trunc(Number(d.n)),
    segments: d.segments.map((s) => ({
      pattern: s.pattern,
      fraction: Number(s.percent) / 100,
      run_length: usesRuns(s.pattern) && s.runLength ? Math.trunc(Number(s.runLength)) : null,
    })),
    perturbation_ratio: Number(d.perturbationPercent) / 100,
    seed: Math.trunc(Number(d.seed)),
  };
  if (d.useCardinality) spec.cardinality = Math.trunc(Number(d.cardinality));
  return spec;
}

/** Клієнтська перевірка (сервер все одно перевіряє повторно). */
export function draftIssues(d: SpecDraft): string[] {
  const out: string[] = [];
  const n = Number(d.n);
  if (!Number.isInteger(n) || n < 2) out.push('n має бути цілим числом ≥ 2');
  else if (n > MAX_N) out.push(`n не може перевищувати ${MAX_N.toLocaleString('uk-UA')}`);

  if (d.segments.length === 0) out.push('потрібен хоча б один сегмент');
  let sum = 0;
  d.segments.forEach((s, i) => {
    const p = Number(s.percent);
    if (!(p > 0 && p <= 100)) out.push(`сегмент ${i + 1}: відсоток має бути в (0, 100]`);
    if (usesRuns(s.pattern) && s.runLength != null && Number(s.runLength) < 1) {
      out.push(`сегмент ${i + 1}: довжина серії має бути ≥ 1`);
    }
    sum += p || 0;
  });
  if (d.segments.length > 0 && Math.abs(sum - 100) > 1e-4) {
    out.push(`сума відсотків сегментів ${sum.toFixed(2)}%, має бути 100%`);
  }

  if (d.useCardinality) {
    const k = Number(d.cardinality);
    if (!Number.isInteger(k) || k < 1) out.push('кардинальність має бути цілим числом ≥ 1');
    else if (Number.isInteger(n) && k > n) out.push('кардинальність не може перевищувати n');
  }
  const pp = Number(d.perturbationPercent);
  if (!(pp >= 0 && pp <= 100)) out.push('частка перестановок має бути в [0, 100]%');
  const seed = Number(d.seed);
  if (!Number.isInteger(seed) || seed < 0 || seed > Number.MAX_SAFE_INTEGER) {
    out.push('seed має бути невід’ємним цілим числом');
  }
  return out;
}

// ───────────────────────────── пресети патернів ─────────────────────────────

export interface PatternPreset {
  id: string;
  label: string;
  segments: Segment[];
  perturbation?: number;
}

export const PATTERN_PRESETS: PatternPreset[] = [
  { id: 'random', label: 'Випадкові', segments: [{ pattern: 'random', fraction: 1 }] },
  { id: 'sorted', label: 'Відсортовані', segments: [{ pattern: 'sorted', fraction: 1 }] },
  { id: 'reversed', label: 'Зворотні', segments: [{ pattern: 'reversed', fraction: 1 }] },
  {
    id: 'nearly1',
    label: 'Майже відсортовані (1%)',
    segments: [{ pattern: 'nearly_sorted', fraction: 1 }],
    perturbation: 0.01,
  },
  {
    id: 'nearly5',
    label: 'Майже відсортовані (5%)',
    segments: [{ pattern: 'nearly_sorted', fraction: 1 }],
    perturbation: 0.05,
  },
  {
    id: 'runs16',
    label: 'Відсортовані серії по 16',
    segments: [{ pattern: 'sorted', fraction: 1, run_length: 16 }],
  },
  {
    id: 'runs256',
    label: 'Відсортовані серії по 256',
    segments: [{ pattern: 'sorted', fraction: 1, run_length: 256 }],
  },
  {
    id: 'half_sorted',
    label: '50% відсортовано + 50% випадкових',
    segments: [
      { pattern: 'sorted', fraction: 0.5 },
      { pattern: 'random', fraction: 0.5 },
    ],
  },
  {
    id: 'half_reversed',
    label: '50% зворотних + 50% випадкових',
    segments: [
      { pattern: 'reversed', fraction: 0.5 },
      { pattern: 'random', fraction: 0.5 },
    ],
  },
];

export function applyPreset(d: SpecDraft, preset: PatternPreset): void {
  d.segments = preset.segments.map((s) => ({
    pattern: s.pattern,
    percent: s.fraction * 100,
    runLength: s.run_length ?? null,
  }));
  if (preset.perturbation != null) d.perturbationPercent = preset.perturbation * 100;
}

// ───────────────────────────── розбір текстових списків ─────────────────────────────

export function parseNumberList(text: string): number[] {
  return text
    .split(/[\s,;]+/)
    .map((s) => s.trim())
    .filter(Boolean)
    .map(Number)
    .filter((x) => Number.isFinite(x) && Number.isInteger(x) && x >= 1);
}

/** Відсотки 0..100 (нуль дозволено). */
export function parsePercentList(text: string): number[] {
  return text
    .split(/[\s,;]+/)
    .map((s) => s.trim())
    .filter(Boolean)
    .map(Number)
    .filter((x) => Number.isFinite(x) && x >= 0 && x <= 100);
}

/** `distinct`, `-` або `none` означають «без дублікатів» (null). */
export function parseCardinalities(text: string): (number | null)[] {
  const out: (number | null)[] = [];
  for (const tok of text.split(/[\s,;]+/).map((s) => s.trim().toLowerCase())) {
    if (!tok) continue;
    if (tok === 'distinct' || tok === 'none' || tok === '-') out.push(null);
    else {
      const k = Number(tok);
      if (Number.isInteger(k) && k >= 1) out.push(k);
    }
  }
  return out;
}

// ───────────────────────────── sweep-и ─────────────────────────────

export interface SweepConfig {
  elems: ElemType[];
  sizes: number[];
  patternIds: string[];
  cardinalities: (number | null)[];
  seed: number;
}

export interface SweepResult {
  profiles: ProfileReq[];
  /** Комбінації, які відкинуто (кардинальність більша за n, n поза межами). */
  skipped: number;
}

/** Декартів добуток: тип × розмір × патерн × кардинальність. */
export function buildSweep(cfg: SweepConfig): SweepResult {
  const profiles: ProfileReq[] = [];
  let skipped = 0;
  for (const elem of cfg.elems) {
    for (const n of cfg.sizes) {
      for (const pid of cfg.patternIds) {
        const preset = PATTERN_PRESETS.find((p) => p.id === pid);
        if (!preset) continue;
        for (const k of cfg.cardinalities) {
          if (n < 2 || n > MAX_N || (k != null && k > n)) {
            skipped++;
            continue;
          }
          const spec: DataSpec = {
            elem,
            n,
            segments: preset.segments.map((s) => ({ ...s })),
            perturbation_ratio: preset.perturbation ?? 0.01,
            seed: cfg.seed,
          };
          if (k != null) spec.cardinality = k;
          profiles.push({
            label: `${ELEM_LABEL[elem]} · n=${n.toLocaleString('uk-UA')} · ${preset.label}${
              k != null ? ` · k=${k.toLocaleString('uk-UA')}` : ''
            }`,
            spec,
          });
        }
      }
    }
  }
  return { profiles, skipped };
}

export interface GridConfig {
  elem: ElemType;
  n: number;
  cardinalities: (number | null)[];
  sortedPercents: number[];
  seed: number;
}

/** Двовимірна сітка для карти переможців: кардинальність × частка відсортованого. */
export function buildGrid(cfg: GridConfig): SweepResult {
  const profiles: ProfileReq[] = [];
  let skipped = 0;
  for (const k of cfg.cardinalities) {
    for (const pct of cfg.sortedPercents) {
      if (cfg.n < 2 || cfg.n > MAX_N || (k != null && k > cfg.n) || pct < 0 || pct > 100) {
        skipped++;
        continue;
      }
      const segments: Segment[] =
        pct <= 0
          ? [{ pattern: 'random', fraction: 1 }]
          : pct >= 100
            ? [{ pattern: 'sorted', fraction: 1 }]
            : [
                { pattern: 'sorted', fraction: pct / 100 },
                { pattern: 'random', fraction: 1 - pct / 100 },
              ];
      const spec: DataSpec = {
        elem: cfg.elem,
        n: cfg.n,
        segments,
        perturbation_ratio: 0.01,
        seed: cfg.seed,
      };
      if (k != null) spec.cardinality = k;
      profiles.push({
        label: `${ELEM_LABEL[cfg.elem]} · n=${cfg.n.toLocaleString('uk-UA')} · ${
          k != null ? `k=${k.toLocaleString('uk-UA')}` : 'унікальні ключі'
        } · ${pct}% відсортовано`,
        spec,
      });
    }
  }
  return { profiles, skipped };
}

// ═══════════════════════════ групування результатів ═══════════════════════════
// Групування клітинок результатів для графіків.


/** Ключ «сімейства» профілів: усе, крім n і seed. */
export function groupKey(s: ResolvedSpec): string {
  const nearly = s.segments.some((x) => x.pattern === 'nearly_sorted');
  return JSON.stringify([
    s.elem,
    s.segments.map((x) => [x.pattern, x.fraction, x.run_length ?? null]),
    s.cardinality ?? null,
    nearly ? s.perturbation_ratio : null,
  ]);
}

export function groupLabel(s: ResolvedSpec): string {
  const segs = s.segments
    .map((x) => {
      const pct = Math.round(x.fraction * 1000) / 10;
      const extra = x.run_length ? `, серії ${x.run_length}` : '';
      return `${PATTERN_LABEL[x.pattern]} ${pct}%${extra}`;
    })
    .join(' + ');
  const nearly = s.segments.some((x) => x.pattern === 'nearly_sorted')
    ? `, перестановок ${Math.round(s.perturbation_ratio * 1000) / 10}%`
    : '';
  const card = s.cardinality != null ? `k=${s.cardinality.toLocaleString('uk-UA')}` : 'унікальні ключі';
  return `${ELEM_LABEL[s.elem]} · ${segs}${nearly} · ${card}`;
}

/** Профіль підходить для карти «кардинальність × відсортованість»: лише sorted/random без серій. */
export function isGridCell(c: CellResult): boolean {
  return c.spec.segments.every(
    (s) => (s.pattern === 'sorted' || s.pattern === 'random') && !s.run_length,
  );
}

export function sortedPct(c: CellResult): number {
  const f = c.spec.segments
    .filter((s) => s.pattern === 'sorted')
    .reduce((a, s) => a + s.fraction, 0);
  return Math.round(f * 100);
}


// ═══════════════════════════ сценарії дослідницьких питань ═══════════════════════════

export interface Scenario {
  id: string;
  label: string;
  question: string;
  mode: 'sweep' | 'grid';
  sweep?: { elems: ElemType[]; sizesText: string; patternIds: string[]; cardText: string };
  grid?: { elem: ElemType; n: number; cardText: string; sortedText: string };
}

export const SCENARIOS: Scenario[] = [
  {
    id: 'q1', label: 'Q1 · Кардинальність × відсортованість',
    question: 'Як дублікати (k) і частка відсортованого змінюють переможця на одному n?',
    mode: 'grid',
    grid: { elem: 'u32', n: 100_000, cardText: 'distinct, 1000, 10', sortedText: '0, 25, 50, 75, 100' },
  },
  {
    id: 'q2', label: 'Q2 · Масштаб n і патерни',
    question: 'Як переможець і ns/елем залежать від n для випадкових, відсортованих, зворотних і майже відсортованих даних?',
    mode: 'sweep',
    sweep: { elems: ['u32'], sizesText: '1000, 10000, 100000, 1000000', patternIds: ['random', 'sorted', 'reversed', 'nearly1', 'nearly5'], cardText: 'distinct' },
  },
  {
    id: 'q3', label: 'Q3 · Тип елемента',
    question: 'Як розмір елемента (u32 / pair / record128) змінює порядок алгоритмів?',
    mode: 'sweep',
    sweep: { elems: ['u32', 'pair', 'record128'], sizesText: '100000', patternIds: ['random', 'nearly1'], cardText: 'distinct, 10' },
  },
  {
    id: 'q4', label: 'Q4 · Майже відсортовані та серії',
    question: 'Чи виграють адаптивні алгоритми на майже відсортованих даних і серіях?',
    mode: 'sweep',
    sweep: { elems: ['u32'], sizesText: '100000', patternIds: ['nearly1', 'nearly5', 'runs16', 'runs256'], cardText: 'distinct' },
  },
];

/** Короткий опис набору профілів: «48 профілів: 2 типи × 4 n × 5 патернів × 3 k». */
export function profileSummary(specs: { elem: ElemType; n: number; cardinality?: number | null; segments?: { pattern: Pattern; fraction: number }[] }[]): string {
  if (!specs.length) return 'профілів немає';
  const uniq = (xs: (string | number)[]) => [...new Set(xs)];
  const parts = [specs.length + ' профілів'];
  const elems = uniq(specs.map((s) => ELEM_LABEL[s.elem]));
  if (elems.length > 1) parts.push(`${elems.length} типи`);
  const ns = uniq(specs.map((s) => s.n)).sort((a, b) => Number(a) - Number(b));
  if (ns.length > 1) parts.push(`${ns.length} n`);
  else parts.push(`n=${fmtInt(Number(ns[0]))}`);
  const pats = uniq(specs.flatMap((s) => (s.segments ?? []).map((x) => x.pattern)));
  if (pats.length > 1) parts.push(`${pats.length} патернів`);
  const cards = uniq(specs.map((s) => (s.cardinality == null ? 'distinct' : `k=${s.cardinality}`)));
  if (cards.length > 1) parts.push(`${cards.length} кардинальності`);
  return parts.join(' · ');
}

/** Markdown-зведення клітинок (для вставки в текст курсової). */
export function markdownSummary(cells: CellResult[]): string {
  const lines = ['# SortLab — зведення результатів', '',
    '| Профіль | n | Переможець | × відносно бази | Медіана переможця |', '|---|---|---|---|---|'];
  for (const c of cells) {
    const v = c.verdict;
    const winner = !v ? '—' : v.outcome === 'tie' ? `нічия (${v.algorithms.map((a) => ALGO_SHORT[a]).join('/')})` : ALGO_SHORT[v.algorithms[0]];
    const wr = v?.outcome === 'winner' ? c.results.find((r) => r.algorithm === v.algorithms[0]) : undefined;
    lines.push(`| ${c.label.replaceAll('|', '/')} | ${fmtInt(c.spec.n)} | ${winner} | ${wr?.speedup != null ? '×' + wr.speedup.toFixed(2) : '—'} | ${fmtNs(wr?.time_ns?.median)} |`);
  }
  return lines.join('\n') + '\n';
}

/** Завантажує PNG активного ECharts-графіка (шукає `data-chart="<name>"`). */
export function downloadChartPng(name: string, file: string): boolean {
  const el = document.querySelector(`[data-chart="${name}"]`);
  const inst = el ? echarts.getInstanceByDom(el as HTMLElement) : undefined;
  const url = inst?.getDataURL({ type: 'png', pixelRatio: 2 });
  if (!url) return false;
  const a = document.createElement('a'); a.href = url; a.download = file; a.click();
  return true;
}

// ═══════════════════════════ графіки (Svelte action) ═══════════════════════════

export type ChartOption = Record<string, unknown>;

function withDefaults(option: ChartOption): EChartsCoreOption {
  return { backgroundColor: 'transparent', animation: false, ...option } as EChartsCoreOption;
}

/** `<div use:chart={option}>`: створює екземпляр ECharts, оновлює його при зміні option. */
export function chart(node: HTMLElement, option: ChartOption | null) {
  const dark = window.matchMedia('(prefers-color-scheme: dark)').matches;
  const inst = echarts.init(node, dark ? 'dark' : undefined);
  const observer = new ResizeObserver(() => inst.resize());
  observer.observe(node);
  if (option) inst.setOption(withDefaults(option), true);
  return {
    update(next: ChartOption | null) {
      if (next) inst.setOption(withDefaults(next), true);
      else inst.clear();
    },
    destroy() {
      observer.disconnect();
      inst.dispose();
    },
  };
}
