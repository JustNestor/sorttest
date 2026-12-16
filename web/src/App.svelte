<script lang="ts">
  import { onMount } from 'svelte';
  import {
    ALGO_COLOR,
    ALGO_LABEL,
    ALGO_SHORT,
    ALL_ALGOS,
    ELEM_LABEL,
    MAX_PROFILES,
    PATTERN_LABEL,
    PATTERN_PRESETS,
    api,
    applyPreset,
    buildGrid,
    buildSweep,
    chart,
    csvUrl,
    defaultDraft,
    draftIssues,
    draftToSpec,
    errorMessage,
    fmtBytes,
    fmtInt,
    fmtNs,
    fmtNum,
    fmtPct,
    groupKey,
    groupLabel,
    isActive,
    isGridCell,
    jsonUrl,
    parseCardinalities,
    parseNumberList,
    parsePercentList,
    SCENARIOS,
    profileSummary,
    markdownSummary,
    downloadChartPng,
    sleep,
    sortedPct,
    usesRuns,
  } from './lib';
  import WinnerMatrix from './components/WinnerMatrix.svelte';
  import CellDiagnostics from './components/CellDiagnostics.svelte';
  import type {
    Algo,
    AlgoResult,
    CellResult,
    ChartOption,
    DataFeatures,
    ElemType,
    ExperimentResults,
    JobStatus,
    ProfileReq,
    SortResponse,
    SpecDraft,
    SweepResult,
    TransportResponse,
  } from './lib';

  // ═════════════════════════════ загальне ═════════════════════════════

  type Tab = 'experiment' | 'sort' | 'transport';
  const TABS: { id: Tab; label: string }[] = [
    { id: 'experiment', label: 'Експеримент' },
    { id: 'sort', label: 'Один запуск' },
    { id: 'transport', label: 'JSON проти бінарного' },
  ];
  const ELEMS: ElemType[] = ['u32', 'pair', 'record128'];
  const PATTERNS = Object.keys(PATTERN_LABEL) as (keyof typeof PATTERN_LABEL)[];

  let tab = $state<Tab>('experiment');
  let scenarioId = $state('q2');
  let settingsOpen = $state(true);
  type ResultView = 'summary' | 'time' | 'heatmap' | 'matrix' | 'cell' | 'raw';
  let resultView = $state<ResultView>('summary');
  let fElem = $state<'all' | ElemType>('all');
  let fPattern = $state('all');
  let fN = $state('all');
  let fCard = $state('all');
  let server = $state<{ ok: boolean; version?: string }>({ ok: false });

  onMount(() => {
    const check = async () => {
      try {
        const h = await api.health();
        server = { ok: true, version: h.version };
      } catch {
        server = { ok: false };
      }
    };
    void check();
    const timer = setInterval(check, 10_000);
    return () => clearInterval(timer);
  });

  // ═════════════════════════════ форма специфікації ═════════════════════════════

  interface FeatState {
    features: DataFeatures | null;
    error: string | null;
    loading: boolean;
  }
  const newFeat = (): FeatState => ({ features: null, error: null, loading: false });

  async function loadFeatures(d: SpecDraft, f: FeatState) {
    f.loading = true;
    f.error = null;
    try {
      f.features = (await api.features(draftToSpec(d))).features;
    } catch (e) {
      f.features = null;
      f.error = errorMessage(e);
    } finally {
      f.loading = false;
    }
  }

  /** Скидає показані ознаки, коли змінюється чернетка. */
  function watchDraft(d: SpecDraft, f: FeatState) {
    $effect(() => {
      JSON.stringify(d);
      f.features = null;
      f.error = null;
    });
  }

  function addSegment(d: SpecDraft) {
    d.segments.push({ pattern: 'random', percent: 0, runLength: null });
  }

  /** Дописує в останній сегмент залишок до 100%. */
  function fillRest(d: SpecDraft) {
    const last = d.segments[d.segments.length - 1];
    if (!last) return;
    const others = d.segments.slice(0, -1).reduce((a, s) => a + Number(s.percent || 0), 0);
    last.percent = Math.max(0, Math.round((100 - others) * 1000) / 1000);
  }

  // ═════════════════════════════ вкладка «Експеримент» ═════════════════════════════

  const EXP_KEY = 'sortlab.job';
  type Mode = 'sweep' | 'grid' | 'manual';

  let mode = $state<Mode>('sweep');
  let sweepElems = $state<ElemType[]>(['u32']);
  let sizesText = $state('1000, 10000, 100000, 1000000');
  let patternIds = $state<string[]>(['random', 'sorted', 'reversed', 'nearly1', 'nearly5']);
  let cardText = $state('distinct, 1000, 10');
  let sweepSeed = $state(42);

  let gridElem = $state<ElemType>('u32');
  let gridN = $state(100_000);
  let gridCardText = $state('distinct, 1000, 10');
  let gridSortedText = $state('0, 25, 50, 75, 100');
  let gridSeed = $state(42);

  let expDraft = $state<SpecDraft>(defaultDraft());
  let expFeat = $state<FeatState>(newFeat());
  let manualLabel = $state('');
  watchDraft(expDraft, expFeat);

  let profiles = $state<ProfileReq[]>([]);
  let profileNote = $state('');

  let algos = $state<Algo[]>(['merge', 'quick', 'heap', 'std_unstable', 'std_stable']);
  let repeats = $state(15);
  let warmup = $state(3);
  let baseline = $state<Algo>('std_unstable');

  let jobId = $state<string | null>(null);
  let status = $state<JobStatus | null>(null);
  let results = $state<ExperimentResults | null>(null);
  let expError = $state<string | null>(null);
  let starting = $state(false);
  let pollToken = 0;

  function applyGenerated(r: SweepResult, append: boolean) {
    profiles = append ? [...profiles, ...r.profiles] : r.profiles;
    profileNote = r.skipped
      ? `Пропущено комбінацій: ${r.skipped} (кардинальність більша за n або n поза межами).`
      : '';
  }

  function generateSweep(append: boolean) {
    const cards = parseCardinalities(cardText);
    applyGenerated(
      buildSweep({
        elems: sweepElems,
        sizes: parseNumberList(sizesText),
        patternIds,
        cardinalities: cards.length ? cards : [null],
        seed: Number(sweepSeed),
      }),
      append,
    );
  }

  function generateGrid(append: boolean) {
    const cards = parseCardinalities(gridCardText);
    const percents = parsePercentList(gridSortedText);
    applyGenerated(
      buildGrid({
        elem: gridElem,
        n: Math.trunc(Number(gridN)),
        cardinalities: cards.length ? cards : [null],
        sortedPercents: percents.length ? percents : [0, 50, 100],
        seed: Number(gridSeed),
      }),
      append,
    );
  }

  function applyScenario() {
    const sc = SCENARIOS.find((x) => x.id === scenarioId);
    if (!sc) return;
    mode = sc.mode;
    if (sc.mode === 'grid' && sc.grid) {
      gridElem = sc.grid.elem; gridN = sc.grid.n;
      gridCardText = sc.grid.cardText; gridSortedText = sc.grid.sortedText;
      generateGrid(false);
    } else if (sc.sweep) {
      sweepElems = [...sc.sweep.elems]; sizesText = sc.sweep.sizesText;
      patternIds = [...sc.sweep.patternIds]; cardText = sc.sweep.cardText;
      generateSweep(false);
    }
  }

  function downloadMd() {
    if (!results) return;
    const blob = new Blob([markdownSummary(sliceCells)], { type: 'text/markdown' });
    const a = document.createElement('a');
    a.href = URL.createObjectURL(blob); a.download = `sortlab-${results.id}-summary.md`; a.click();
    URL.revokeObjectURL(a.href);
  }

  function addManual() {
    const spec = draftToSpec(expDraft);
    const label =
      manualLabel.trim() ||
      `${ELEM_LABEL[spec.elem]} · n=${spec.n.toLocaleString('uk-UA')} · власний профіль ${profiles.length + 1}`;
    profiles = [...profiles, { label, spec }];
    manualLabel = '';
  }

  const removeProfile = (i: number) => (profiles = profiles.filter((_, idx) => idx !== i));

  const estimate = $derived.by(() => {
    const perAlgo = Number(repeats) + Number(warmup) + 1;
    const maxN = profiles.reduce((m, p) => Math.max(m, p.spec.n), 0);
    return { sorts: profiles.length * algos.length * perAlgo, maxN };
  });

  const running = $derived(status != null && isActive(status.state));
  const canStart = $derived(
    !starting &&
      !running &&
      profiles.length > 0 &&
      profiles.length <= MAX_PROFILES &&
      algos.length > 0 &&
      Number(repeats) >= 1,
  );

  async function startExperiment() {
    expError = null;
    results = null;
    starting = true;
    try {
      const created = await api.createExperiment({
        profiles,
        algorithms: algos,
        repeats: Number(repeats),
        warmup: Number(warmup),
        baseline,
      });
      jobId = created.id;
      localStorage.setItem(EXP_KEY, created.id);
      status = {
        id: created.id,
        state: 'queued',
        done: 0,
        total: created.total,
        cancel_requested: false,
        error: null,
        started_unix_ms: null,
        finished_unix_ms: null,
      };
      void poll(created.id);
    } catch (e) {
      expError = errorMessage(e);
    } finally {
      starting = false;
    }
  }

  async function poll(id: string) {
    const token = ++pollToken;
    while (token === pollToken) {
      try {
        const st = await api.experimentStatus(id);
        if (token !== pollToken) return;
        status = st;
        if (!isActive(st.state)) {
          results = await api.experimentResults(id);
          settingsOpen = false;
          resultView = 'summary';
          if (st.state === 'failed') expError = st.error ?? 'Експеримент завершився з помилкою';
          return;
        }
      } catch (e) {
        if (token === pollToken) expError = errorMessage(e);
        return;
      }
      await sleep(500);
    }
  }

  async function cancelExperiment() {
    if (!jobId) return;
    try {
      await api.cancelExperiment(jobId);
    } catch (e) {
      expError = errorMessage(e);
    }
  }

  onMount(() => {
    // відновлення після перезавантаження сторінки
    const saved = localStorage.getItem(EXP_KEY);
    if (saved) {
      api
        .experimentStatus(saved)
        .then((st) => {
          jobId = saved;
          status = st;
          void poll(saved);
        })
        .catch(() => localStorage.removeItem(EXP_KEY));
    }
    return () => {
      pollToken++;
    };
  });

  // ═════════════════════════════ результати: таблиця ═════════════════════════════

  type SortKey = 'cell' | 'n' | 'algorithm' | 'median' | 'per_elem' | 'cmp_norm' | 'moves' | 'speedup';
  const COLS: { key: SortKey; label: string }[] = [
    { key: 'cell', label: 'Профіль' },
    { key: 'n', label: 'n' },
    { key: 'algorithm', label: 'Алгоритм' },
    { key: 'median', label: 'Медіана' },
    { key: 'cmp_norm', label: 'cmp/(n·log₂n)' },
    { key: 'moves', label: 'Переміщення' },
    { key: 'speedup', label: 'Прискорення' },
  ];

  interface Row {
    cell: CellResult;
    r: AlgoResult;
    mark: '' | 'winner' | 'tie';
  }

  let sortKey = $state<SortKey>('cell');
  let sortDir = $state<1 | -1>(1);
  let filterText = $state('');
  let filterAlgo = $state<'all' | Algo>('all');
  let rowLimit = $state(200);

  const cells = $derived(results?.cells ?? []);
  const planAlgos = $derived(results?.plan.algorithms ?? []);

  function markOf(cell: CellResult, a: Algo): '' | 'winner' | 'tie' {
    const v = cell.verdict;
    if (!v || !v.algorithms.includes(a)) return '';
    return v.outcome;
  }

  function rowValue(row: Row, key: SortKey): number | string | null {
    switch (key) {
      case 'cell':
        return row.cell.index;
      case 'n':
        return row.cell.spec.n;
      case 'algorithm':
        return row.r.algorithm;
      case 'median':
        return row.r.time_ns?.median ?? null;
      case 'per_elem':
        return row.r.ns_per_elem;
      case 'cmp_norm':
        return row.r.comparisons_norm;
      case 'moves':
        return row.r.moves;
      case 'speedup':
        return row.r.speedup;
    }
  }

  function setSort(key: SortKey) {
    if (sortKey === key) sortDir = sortDir === 1 ? -1 : 1;
    else {
      sortKey = key;
      sortDir = 1;
    }
  }

  const rows = $derived.by((): Row[] =>
    sliceCells.flatMap((cell) =>
      cell.results.map((r) => ({ cell, r, mark: markOf(cell, r.algorithm) })),
    ),
  );

  const view = $derived.by((): Row[] => {
    const q = filterText.trim().toLowerCase();
    const list = rows.filter(
      (row) =>
        (filterAlgo === 'all' || row.r.algorithm === filterAlgo) &&
        (!q || row.cell.label.toLowerCase().includes(q)),
    );
    return list.sort((a, b) => {
      const va = rowValue(a, sortKey);
      const vb = rowValue(b, sortKey);
      if (va == null && vb == null) return 0;
      if (va == null) return 1;
      if (vb == null) return -1;
      const c =
        typeof va === 'string' && typeof vb === 'string'
          ? va.localeCompare(vb)
          : Number(va) - Number(vb);
      return c * sortDir || a.cell.index - b.cell.index;
    });
  });

  const wins = $derived.by(() => {
    const count = new Map<Algo, number>();
    let ties = 0;
    let none = 0;
    for (const c of cells) {
      if (!c.verdict) none++;
      else if (c.verdict.outcome === 'tie') ties++;
      else {
        const a = c.verdict.algorithms[0];
        count.set(a, (count.get(a) ?? 0) + 1);
      }
    }
    return { count: [...count.entries()].sort((a, b) => b[1] - a[1]), ties, none };
  });

  // ── зріз результатів (структурні фільтри) ──
  const patternCat = (c: CellResult) =>
    c.spec.segments.length === 1 ? c.spec.segments[0].pattern : 'mixed';
  const sliceCells = $derived.by((): CellResult[] =>
    cells.filter((c) =>
      (fElem === 'all' || c.spec.elem === fElem) &&
      (fPattern === 'all' || patternCat(c) === fPattern) &&
      (fN === 'all' || String(c.spec.n) === fN) &&
      (fCard === 'all' || String(c.spec.cardinality ?? 'distinct') === fCard),
    ),
  );
  const sliceNs = $derived([...new Set(cells.map((c) => c.spec.n))].sort((a, b) => a - b));
  const sliceCards = $derived([...new Set(cells.map((c) => String(c.spec.cardinality ?? 'distinct')))]);

  /** Переможець за кожною клітинкою зрізу: короткий підпис для виду «Зведення». */
  const winnerText = (c: CellResult): string => {
    const v = c.verdict;
    if (!v) return '—';
    if (v.outcome === 'tie') return `≈ ${v.algorithms.map((a) => ALGO_SHORT[a]).join('/')}`;
    const r = c.results.find((x) => x.algorithm === v.algorithms[0]);
    return `${ALGO_SHORT[v.algorithms[0]]}${r?.speedup != null ? ` ×${r.speedup.toFixed(2)}` : ''}`;
  };

  // ═════════════════════════════ результати: графіки ═════════════════════════════

  // 1) час від n (log–log) для вибраного «сімейства» профілів
  interface Group {
    key: string;
    label: string;
    cells: CellResult[];
  }
  let lineSel = $state('');
  let yMode = $state<'median' | 'per_elem'>('median');

  const lineGroups = $derived.by((): Group[] => {
    const m = new Map<string, Group>();
    for (const c of cells) {
      const k = groupKey(c.spec);
      let g = m.get(k);
      if (!g) {
        g = { key: k, label: groupLabel(c.spec), cells: [] };
        m.set(k, g);
      }
      g.cells.push(c);
    }
    for (const g of m.values()) g.cells.sort((a, b) => a.spec.n - b.spec.n);
    return [...m.values()];
  });

  const activeLine = $derived(
    lineGroups.find((g) => g.key === lineSel) ??
      lineGroups.find((g) => new Set(g.cells.map((c) => c.spec.n)).size > 1) ??
      lineGroups[0],
  );

  const lineOption = $derived.by((): ChartOption | null => {
    const g = activeLine;
    if (!g) return null;
    const series = planAlgos.map((a) => ({
      name: ALGO_LABEL[a],
      type: 'line',
      symbolSize: 6,
      itemStyle: { color: ALGO_COLOR[a] },
      lineStyle: { color: ALGO_COLOR[a] },
      data: g.cells.flatMap((c) => {
        const r = c.results.find((x) => x.algorithm === a);
        if (!r || !r.time_ns) return [];
        const scale = yMode === 'median' ? 1 : 1 / c.spec.n;
        return [
          {
            value: [c.spec.n, r.time_ns.median * scale],
            ci: [r.time_ns.ci_low * scale, r.time_ns.ci_high * scale],
          },
        ];
      }),
    }));
    return {
      legend: { top: 0 },
      grid: { left: 80, right: 24, top: 44, bottom: 50 },
      tooltip: {
        trigger: 'item',
        formatter: (p: any) =>
          `${p.seriesName}<br/>n = ${fmtInt(p.value[0])}<br/>${fmtNs(p.value[1])}` +
          `<br/>95% CI: ${fmtNs(p.data.ci[0])} – ${fmtNs(p.data.ci[1])}`,
      },
      xAxis: { type: 'log', name: 'n', nameLocation: 'middle', nameGap: 30 },
      yAxis: {
        type: 'log',
        name: yMode === 'median' ? 'час сортування' : 'на елемент',
        axisLabel: { formatter: (v: number) => fmtNs(v) },
      },
      series,
    };
  });

  // 2) карта переможців: кардинальність × частка відсортованого
  let heatSel = $state('');

  const heatGroups = $derived.by((): Group[] => {
    const m = new Map<string, Group>();
    for (const c of cells) {
      if (!isGridCell(c)) continue;
      const k = `${c.spec.elem}|${c.spec.n}`;
      let g = m.get(k);
      if (!g) {
        g = { key: k, label: `${ELEM_LABEL[c.spec.elem]} · n=${fmtInt(c.spec.n)}`, cells: [] };
        m.set(k, g);
      }
      g.cells.push(c);
    }
    return [...m.values()].filter((g) => g.cells.length >= 2);
  });

  const activeHeat = $derived(heatGroups.find((g) => g.key === heatSel) ?? heatGroups[0]);

  const heatOption = $derived.by((): ChartOption | null => {
    const g = activeHeat;
    if (!g) return null;
    const card = (c: CellResult) => c.spec.cardinality ?? Infinity;
    const xs = [...new Set(g.cells.map(card))].sort((a, b) => b - a);
    const ys = [...new Set(g.cells.map(sortedPct))].sort((a, b) => a - b);
    const data: { value: number[]; text: string }[] = [];
    for (const c of g.cells) {
      const v = c.verdict;
      if (!v) continue;
      const first = v.algorithms[0];
      const sp = c.results.find((r) => r.algorithm === first)?.speedup;
      data.push({
        value: [
          xs.indexOf(card(c)),
          ys.indexOf(sortedPct(c)),
          v.outcome === 'winner' ? planAlgos.indexOf(first) : -1,
        ],
        text:
          v.outcome === 'winner'
            ? `${ALGO_SHORT[first]}${sp != null ? `\n×${sp.toFixed(2)}` : ''}`
            : `≈\n${v.algorithms.map((a) => ALGO_SHORT[a]).join('/')}`,
      });
    }
    return {
      grid: { left: 90, right: 24, top: 56, bottom: 50 },
      tooltip: {
        formatter: (p: any) => `${p.data.text.replace('\n', ' ')}`,
      },
      xAxis: {
        type: 'category',
        name: 'кардинальність',
        nameLocation: 'middle',
        nameGap: 30,
        data: xs.map((k) => (k === Infinity ? 'унікальні' : `k=${fmtInt(k)}`)),
        splitArea: { show: true },
      },
      yAxis: {
        type: 'category',
        name: 'відсортовано',
        data: ys.map((p) => `${p}%`),
        splitArea: { show: true },
      },
      visualMap: {
        type: 'piecewise',
        dimension: 2,
        orient: 'horizontal',
        left: 'center',
        top: 0,
        pieces: [
          ...planAlgos.map((a, i) => ({ value: i, label: ALGO_SHORT[a], color: ALGO_COLOR[a] })),
          { value: -1, label: 'нічия', color: '#9ca3af' },
        ],
      },
      series: [
        {
          type: 'heatmap',
          data,
          label: { show: true, formatter: (p: any) => p.data.text, fontSize: 11, color: '#fff' },
        },
      ],
    };
  });

  // 3) розкид замірів і лічильники для вибраної клітинки
  let cellSel = $state(0);
  const activeCell = $derived(cells.find((c) => c.index === cellSel) ?? cells[0]);

  const boxOption = $derived.by((): ChartOption | null => {
    const c = activeCell;
    if (!c) return null;
    const items = c.results.filter((r) => r.time_ns);
    if (!items.length) return null;
    return {
      grid: { left: 80, right: 24, top: 24, bottom: 50 },
      tooltip: { trigger: 'item' },
      xAxis: { type: 'category', data: items.map((r) => ALGO_LABEL[r.algorithm]) },
      yAxis: { type: 'log', name: 'час сортування', axisLabel: { formatter: (v: number) => fmtNs(v) } },
      series: [
        {
          type: 'boxplot',
          data: items.map((r) => {
            const t = r.time_ns!;
            return [t.min, t.q1, t.median, t.q3, t.max];
          }),
        },
      ],
    };
  });

  const cmpOption = $derived.by((): ChartOption | null => {
    const c = activeCell;
    if (!c) return null;
    const items = c.results.filter((r) => r.comparisons_norm != null);
    if (!items.length) return null;
    return {
      grid: { left: 60, right: 24, top: 24, bottom: 50 },
      tooltip: { trigger: 'item' },
      xAxis: { type: 'category', data: items.map((r) => ALGO_LABEL[r.algorithm]) },
      yAxis: { type: 'value', name: 'cmp / (n·log₂n)' },
      series: [
        {
          type: 'bar',
          data: items.map((r) => ({
            value: r.comparisons_norm,
            itemStyle: { color: ALGO_COLOR[r.algorithm] },
          })),
          label: { show: true, position: 'top', formatter: (p: any) => Number(p.value).toFixed(2) },
        },
      ],
    };
  });

  // ═════════════════════════════ вкладка «Один запуск» ═════════════════════════════

  let sortDraft = $state<SpecDraft>(defaultDraft());
  let sortFeat = $state<FeatState>(newFeat());
  watchDraft(sortDraft, sortFeat);
  let sortAlgo = $state<Algo>('merge');
  let sortRepeats = $state(5);
  let sortWarmup = $state(1);
  let sortBusy = $state(false);
  let sortError = $state<string | null>(null);
  let sortResult = $state<SortResponse | null>(null);

  async function runSort() {
    sortBusy = true;
    sortError = null;
    try {
      sortResult = await api.sort({
        algorithm: sortAlgo,
        spec: draftToSpec(sortDraft),
        repeats: Number(sortRepeats),
        warmup: Number(sortWarmup),
      });
    } catch (e) {
      sortResult = null;
      sortError = errorMessage(e);
    } finally {
      sortBusy = false;
    }
  }

  // ═════════════════════════════ вкладка «JSON проти бінарного» ═════════════════════════════

  let trDraft = $state<SpecDraft>({ ...defaultDraft(), elem: 'record128', n: 100_000 });
  let trFeat = $state<FeatState>(newFeat());
  watchDraft(trDraft, trFeat);
  let trRepeats = $state(10);
  let trAlgo = $state<Algo>('std_unstable');
  let trBusy = $state(false);
  let trError = $state<string | null>(null);
  let trResult = $state<TransportResponse | null>(null);

  async function runTransport() {
    trBusy = true;
    trError = null;
    try {
      trResult = await api.transport({
        spec: draftToSpec(trDraft),
        repeats: Number(trRepeats),
        algorithm: trAlgo,
      });
    } catch (e) {
      trResult = null;
      trError = errorMessage(e);
    } finally {
      trBusy = false;
    }
  }

  const trOption = $derived.by((): ChartOption | null => {
    const t = trResult;
    if (!t) return null;
    const ms = (ns: number | null | undefined) => (ns == null ? null : ns / 1e6);
    return {
      legend: { top: 0 },
      grid: { left: 70, right: 24, top: 44, bottom: 40 },
      tooltip: { trigger: 'axis', valueFormatter: (v: number) => (v == null ? '—' : `${v.toFixed(3)} мс`) },
      xAxis: {
        type: 'category',
        data: ['JSON', 'Бінарний', `Сортування (${ALGO_LABEL[t.sort_algorithm]})`],
      },
      yAxis: { type: 'value', name: 'мс' },
      series: [
        {
          name: 'Кодування',
          type: 'bar',
          stack: 'total',
          itemStyle: { color: '#3b82f6' },
          data: [ms(t.json.encode_ns_median), ms(t.binary.encode_ns_median), null],
        },
        {
          name: 'Декодування',
          type: 'bar',
          stack: 'total',
          itemStyle: { color: '#10b981' },
          data: [ms(t.json.decode_ns_median), ms(t.binary.decode_ns_median), null],
        },
        {
          name: 'Сортування',
          type: 'bar',
          stack: 'total',
          itemStyle: { color: '#f59e0b' },
          data: [null, null, ms(t.sort_median_ns)],
        },
      ],
    };
  });
</script>

<!-- ═════════════════════════════ повторювана форма специфікації ═════════════════════════════ -->

{#snippet specForm(d: SpecDraft, f: FeatState)}
  {@const issues = draftIssues(d)}
  {@const sum = d.segments.reduce((a, s) => a + Number(s.percent || 0), 0)}
  <div class="space-y-3">
    <div class="grid grid-cols-2 gap-3 sm:grid-cols-4">
      <div>
        <label class="label" for="elem">Тип елемента</label>
        <select id="elem" class="input" bind:value={d.elem}>
          {#each ELEMS as e (e)}<option value={e}>{ELEM_LABEL[e]}</option>{/each}
        </select>
      </div>
      <div>
        <label class="label" for="n">n</label>
        <input id="n" class="input" type="number" min="2" step="1" bind:value={d.n} />
      </div>
      <div>
        <label class="label" for="seed">seed</label>
        <input id="seed" class="input" type="number" min="0" step="1" bind:value={d.seed} />
      </div>
      <div>
        <label class="label" for="pert">Перестановки (для майже відсортованих), %</label>
        <input id="pert" class="input" type="number" min="0" max="100" step="0.1" bind:value={d.perturbationPercent} />
      </div>
    </div>

    <div class="flex flex-wrap items-end gap-3">
      <label class="flex items-center gap-2 text-sm">
        <input type="checkbox" bind:checked={d.useCardinality} />
        Обмежити кількість різних значень (кардинальність k)
      </label>
      {#if d.useCardinality}
        <div class="w-40">
          <input class="input" type="number" min="1" step="1" bind:value={d.cardinality} aria-label="k" />
        </div>
      {:else}
        <span class="text-xs text-zinc-500">без дублікатів: ключі — перестановка 0..n</span>
      {/if}
    </div>

    <div>
      <div class="mb-1 flex flex-wrap items-center gap-2">
        <span class="label !mb-0">Сегменти масиву</span>
        <select
          class="input !w-auto"
          onchange={(e) => {
            const p = PATTERN_PRESETS.find((x) => x.id === e.currentTarget.value);
            if (p) applyPreset(d, p);
            e.currentTarget.value = '';
          }}
          aria-label="Пресет"
        >
          <option value="">Пресет…</option>
          {#each PATTERN_PRESETS as p (p.id)}<option value={p.id}>{p.label}</option>{/each}
        </select>
        <button class="btn" onclick={() => addSegment(d)}>+ сегмент</button>
        <button class="btn" onclick={() => fillRest(d)} title="Останньому сегменту — залишок до 100%">
          Доповнити до 100%
        </button>
        <span class="text-xs {Math.abs(sum - 100) > 1e-4 ? 'text-rose-500' : 'text-zinc-500'}">
          сума: {fmtNum(sum, 2)}%
        </span>
      </div>
      <div class="space-y-2">
        {#each d.segments as s, i (i)}
          <div class="grid grid-cols-[1fr_6rem_7rem_auto] items-center gap-2">
            <select class="input" bind:value={s.pattern}>
              {#each PATTERNS as p (p)}<option value={p}>{PATTERN_LABEL[p]}</option>{/each}
            </select>
            <div class="relative">
              <input class="input pr-6" type="number" min="0" max="100" step="any" bind:value={s.percent} aria-label="Частка, %" />
              <span class="pointer-events-none absolute right-2 top-1.5 text-sm text-zinc-400">%</span>
            </div>
            {#if usesRuns(s.pattern)}
              <input class="input" type="number" min="1" step="1" placeholder="серія: всі" bind:value={s.runLength} aria-label="Довжина серії" />
            {:else}
              <span></span>
            {/if}
            <button
              class="btn"
              disabled={d.segments.length <= 1}
              onclick={() => d.segments.splice(i, 1)}
              aria-label="Прибрати сегмент">✕</button
            >
          </div>
        {/each}
      </div>
    </div>

    {#if issues.length}
      <ul class="list-disc space-y-0.5 pl-5 text-xs text-amber-600 dark:text-amber-400">
        {#each issues as msg (msg)}<li>{msg}</li>{/each}
      </ul>
    {/if}

    <div class="flex items-center gap-2">
        <button class="btn" disabled={f.loading || issues.length > 0} onclick={() => loadFeatures(d, f)}>
          {f.loading ? 'Рахую…' : 'Показати ознаки даних'}
        </button>
        {#if f.error}<span class="text-xs text-rose-500">{f.error}</span>{/if}
      </div>
      {#if f.features}
        {@const x = f.features}
        <dl class="grid grid-cols-2 gap-x-4 gap-y-1 rounded-lg bg-zinc-50 p-3 text-sm sm:grid-cols-5 dark:bg-zinc-800/50">
          <div><dt class="label !mb-0">унікальних</dt><dd>{fmtInt(x.distinct)} ({fmtPct(x.distinct_ratio)})</dd></div>
          <div><dt class="label !mb-0">серій (runs)</dt><dd>{fmtInt(x.runs)}</dd></div>
          <div><dt class="label !mb-0">впорядкованих пар</dt><dd>{fmtPct(x.sorted_pair_ratio)}</dd></div>
          <div><dt class="label !mb-0">інверсій</dt><dd>{fmtInt(x.inversions)}</dd></div>
          <div><dt class="label !mb-0">частка інверсій</dt><dd>{fmtPct(x.inversion_ratio, 2)}</dd></div>
        </dl>
      {/if}
  </div>
{/snippet}

<!-- ═════════════════════════════ сторінка ═════════════════════════════ -->

<div class="mx-auto max-w-7xl space-y-4 p-4">
  <header class="flex flex-wrap items-center justify-between gap-3">
    <div>
      <h1 class="text-xl font-semibold">sortlab</h1>
      <p class="text-sm text-zinc-500">Дослідження алгоритмів сортування для різних типів даних</p>
    </div>
    <span class="chip {server.ok ? '!bg-emerald-100 !text-emerald-800 dark:!bg-emerald-900/40 dark:!text-emerald-300' : '!bg-rose-100 !text-rose-800 dark:!bg-rose-900/40 dark:!text-rose-300'}">
      {server.ok ? `сервер v${server.version}` : 'сервер недоступний'}
    </span>
  </header>

  <nav class="flex flex-wrap gap-2">
    {#each TABS as t (t.id)}
      <button class="btn" class:btn-primary={tab === t.id} onclick={() => (tab = t.id)}>{t.label}</button>
    {/each}
  </nav>

  <!-- ───────────── Експеримент ───────────── -->
  <section class="space-y-4" class:hidden={tab !== 'experiment'}>
    <div class="card" class:hidden={!!results && !running && !settingsOpen}>
      <h2 class="h2">1. Профілі даних</h2>
      <div class="mb-4 flex flex-wrap items-end gap-2">
        <div class="min-w-64">
          <label class="label" for="scenario">Сценарій дослідження</label>
          <select id="scenario" class="input" bind:value={scenarioId}>
            {#each SCENARIOS as sc (sc.id)}<option value={sc.id}>{sc.label}</option>{/each}
          </select>
        </div>
        <button class="btn" onclick={applyScenario}>Застосувати сценарій</button>
        <p class="w-full text-xs text-zinc-500">{SCENARIOS.find((x) => x.id === scenarioId)?.question}</p>
      </div>
      <div class="mb-4 flex flex-wrap gap-2">
        <button class="btn" class:btn-primary={mode === 'sweep'} onclick={() => (mode = 'sweep')}>Добуток параметрів</button>
        <button class="btn" class:btn-primary={mode === 'grid'} onclick={() => (mode = 'grid')}>Сітка для карти переможців</button>
        <button class="btn" class:btn-primary={mode === 'manual'} onclick={() => (mode = 'manual')}>Власний профіль</button>
      </div>

      {#if mode === 'sweep'}
        <div class="grid gap-4 lg:grid-cols-2">
          <div class="space-y-3">
            <div>
              <span class="label">Типи елементів</span>
              <div class="flex flex-wrap gap-4">
                {#each ELEMS as e (e)}
                  <label class="flex items-center gap-1.5 text-sm">
                    <input type="checkbox" bind:group={sweepElems} value={e} />{ELEM_LABEL[e]}
                  </label>
                {/each}
              </div>
            </div>
            <div>
              <label class="label" for="sizes">Розміри n (через кому)</label>
              <input id="sizes" class="input" bind:value={sizesText} />
            </div>
            <div>
              <label class="label" for="cards">Кардинальність: distinct (унікальні ключі) або k</label>
              <input id="cards" class="input" bind:value={cardText} />
            </div>
            <div class="w-40">
              <label class="label" for="sseed">seed</label>
              <input id="sseed" class="input" type="number" min="0" bind:value={sweepSeed} />
            </div>
          </div>
          <div>
            <span class="label">Патерни</span>
            <div class="grid gap-1">
              {#each PATTERN_PRESETS as p (p.id)}
                <label class="flex items-center gap-1.5 text-sm">
                  <input type="checkbox" bind:group={patternIds} value={p.id} />{p.label}
                </label>
              {/each}
            </div>
          </div>
        </div>
        <div class="mt-4 flex gap-2">
          <button class="btn btn-primary" onclick={() => generateSweep(false)}>Згенерувати (замінити список)</button>
          <button class="btn" onclick={() => generateSweep(true)}>Додати до списку</button>
        </div>
      {:else if mode === 'grid'}
        <p class="mb-3 text-sm text-zinc-500">
          Сітка «кардинальність × частка відсортованого» на одному n: основа для теплової карти переможців.
        </p>
        <div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-5">
          <div>
            <label class="label" for="gelem">Тип</label>
            <select id="gelem" class="input" bind:value={gridElem}>
              {#each ELEMS as e (e)}<option value={e}>{ELEM_LABEL[e]}</option>{/each}
            </select>
          </div>
          <div>
            <label class="label" for="gn">n</label>
            <input id="gn" class="input" type="number" min="2" bind:value={gridN} />
          </div>
          <div>
            <label class="label" for="gcard">Кардинальність</label>
            <input id="gcard" class="input" bind:value={gridCardText} />
          </div>
          <div>
            <label class="label" for="gsorted">Відсортовано, %</label>
            <input id="gsorted" class="input" bind:value={gridSortedText} />
          </div>
          <div>
            <label class="label" for="gseed">seed</label>
            <input id="gseed" class="input" type="number" min="0" bind:value={gridSeed} />
          </div>
        </div>
        <div class="mt-4 flex gap-2">
          <button class="btn btn-primary" onclick={() => generateGrid(false)}>Згенерувати (замінити список)</button>
          <button class="btn" onclick={() => generateGrid(true)}>Додати до списку</button>
        </div>
      {:else}
        {@render specForm(expDraft, expFeat)}
        <div class="mt-4 flex flex-wrap items-end gap-2">
          <div class="w-72">
            <label class="label" for="mlabel">Назва профілю (необов’язково)</label>
            <input id="mlabel" class="input" bind:value={manualLabel} />
          </div>
          <button class="btn btn-primary" disabled={draftIssues(expDraft).length > 0} onclick={addManual}>
            Додати профіль у список
          </button>
        </div>
      {/if}

      {#if profileNote}<p class="mt-3 text-xs text-amber-600 dark:text-amber-400">{profileNote}</p>{/if}

      <div class="mt-5 border-t border-zinc-200 pt-4 dark:border-zinc-800">
        <div class="mb-2 flex items-center justify-between">
          <h3 class="text-sm font-semibold">
            Список профілів: {profiles.length}
            {#if profiles.length > MAX_PROFILES}
              <span class="text-rose-500">(максимум {MAX_PROFILES})</span>
            {/if}
          </h3>
          <button class="btn" disabled={!profiles.length} onclick={() => (profiles = [])}>Очистити</button>
        </div>
        {#if profiles.length}
          <ul class="max-h-56 divide-y divide-zinc-100 overflow-auto rounded-lg border border-zinc-200 text-sm dark:divide-zinc-800 dark:border-zinc-800">
            {#each profiles as p, i (i)}
              <li class="flex items-center justify-between gap-2 px-3 py-1">
                <span class="truncate">{p.label}</span>
                <button class="text-zinc-400 hover:text-rose-500" onclick={() => removeProfile(i)} aria-label="Прибрати">✕</button>
              </li>
            {/each}
          </ul>
        {:else}
          <p class="text-sm text-zinc-500">Список порожній: згенеруйте профілі вище.</p>
        {/if}
      </div>
    </div>

    <div class="card" class:hidden={!!results && !running && !settingsOpen}>
      <h2 class="h2">2. Алгоритми й параметри вимірювання</h2>
      <div class="flex flex-wrap gap-x-5 gap-y-2">
        {#each ALL_ALGOS as a (a)}
          <label class="flex items-center gap-1.5 text-sm">
            <input type="checkbox" bind:group={algos} value={a} />
            <span class="inline-block h-2.5 w-2.5 rounded-full" style="background:{ALGO_COLOR[a]}"></span>
            {ALGO_LABEL[a]}
          </label>
        {/each}
      </div>
      <p class="mt-1 text-xs text-zinc-500">
        insertion квадратичний: сервер пропускає його при n &gt; 50 000 (у результатах буде позначка «пропущено»).
      </p>
      <div class="mt-4 grid gap-3 sm:grid-cols-4">
        <div>
          <label class="label" for="rep">Повторів</label>
          <input id="rep" class="input" type="number" min="1" max="200" bind:value={repeats} />
        </div>
        <div>
          <label class="label" for="warm">Прогрівних запусків</label>
          <input id="warm" class="input" type="number" min="0" max="20" bind:value={warmup} />
        </div>
        <div>
          <label class="label" for="base">База для прискорення</label>
          <select id="base" class="input" bind:value={baseline}>
            {#each ALL_ALGOS as a (a)}<option value={a}>{ALGO_LABEL[a]}</option>{/each}
          </select>
        </div>
        <div class="flex items-end gap-2">
          <button class="btn btn-primary" disabled={!canStart} onclick={startExperiment}>
            {starting ? 'Запуск…' : 'Запустити'}
          </button>
          {#if running}
            <button class="btn btn-danger" disabled={status?.cancel_requested} onclick={cancelExperiment}>
              {status?.cancel_requested ? 'Скасовую…' : 'Скасувати'}
            </button>
          {/if}
        </div>
      </div>
      <p class="mt-2 text-xs text-zinc-500">
        Приблизно {fmtInt(estimate.sorts)} сортувань; найбільший n у списку: {fmtInt(estimate.maxN)}.
        Сервер виконує одну задачу за раз, тому нічого іншого на ньому в цей час не запускайте.
      </p>

      {#if status}
        <div class="mt-4">
          <div class="mb-1 flex justify-between text-xs text-zinc-500">
            <span>Задача {status.id}: {status.state}</span>
            <span>{status.done} / {status.total}</span>
          </div>
          <div class="h-2 overflow-hidden rounded-full bg-zinc-200 dark:bg-zinc-800">
            <div
              class="h-full bg-indigo-500 transition-all"
              style="width:{status.total ? (status.done / status.total) * 100 : 0}%"
            ></div>
          </div>
        </div>
      {/if}
      {#if expError}<p class="mt-3 text-sm text-rose-500">{expError}</p>{/if}
    </div>

{#if results && !running && !settingsOpen}
      <div class="card flex flex-wrap items-center justify-between gap-2">
        <p class="text-sm"><span class="font-medium">Налаштування згорнуто:</span> {profileSummary(results.plan.profiles.map((x) => x.spec))}; повторів {results.plan.opts.repeats}, прогрів {results.plan.opts.warmup}, база {ALGO_LABEL[results.plan.opts.baseline]}.</p>
        <button class="btn" onclick={() => (settingsOpen = true)}>Змінити налаштування</button>
      </div>
    {/if}

    {#if results}
      <div class="card space-y-4">
        <div class="flex flex-wrap items-center justify-between gap-3">
          <h2 class="h2 !mb-0">3. Результати ({results.state})</h2>
          <div class="flex gap-2">
            <button class="btn" onclick={downloadMd}>MD-зведення</button>
            <a class="btn" href={csvUrl(results.id)} download="sortlab-{results.id}.csv">CSV</a>
            <a class="btn" href={jsonUrl(results.id)} download="sortlab-{results.id}.json">JSON</a>
          </div>
        </div>

        {#if results.machine.build === 'debug'}
          <div class="rounded-lg border border-amber-300 bg-amber-50 p-3 text-sm text-amber-800 dark:border-amber-700 dark:bg-amber-900/20 dark:text-amber-300">
            Сервер зібрано в debug-режимі: часи не репрезентативні. Запустіть <code>cargo run --release</code>.
          </div>
        {/if}
        <p class="text-xs text-zinc-500">
          {results.machine.cpu_model ?? results.machine.arch}, {results.machine.logical_cpus} лог. ядер,
          {results.machine.os}, збірка {results.machine.build}, сервер v{results.server_version};
          повторів {results.plan.opts.repeats}, прогрів {results.plan.opts.warmup}, база {ALGO_LABEL[results.plan.opts.baseline]}.
        </p>

        <div class="flex flex-wrap items-center gap-2 text-sm">
          <span class="text-zinc-500">Переможці за клітинками ({cells.length}):</span>
          {#each wins.count as [a, k] (a)}
            <span class="chip"><span class="mr-1.5 inline-block h-2 w-2 rounded-full" style="background:{ALGO_COLOR[a]}"></span>{ALGO_LABEL[a]}: {k}</span>
          {/each}
          <span class="chip">нічиїх: {wins.ties}</span>
          {#if wins.none}<span class="chip">без вердикту: {wins.none}</span>{/if}
        </div>

<div class="flex flex-wrap items-center gap-2 text-sm">
          {#each [['summary', 'Зведення'], ['time', 'Час від n'], ['heatmap', 'Карта переможців'], ['matrix', 'Матриця'], ['cell', 'Клітинка'], ['raw', 'Сирі дані']] as [v, label] (v)}
            <button class="btn" class:btn-primary={resultView === v} onclick={() => (resultView = v as ResultView)}>{label}</button>
          {/each}
        </div>
        <div class="flex flex-wrap items-end gap-2 text-sm">
          <div><span class="label">Тип елемента</span><select class="input !w-auto" bind:value={fElem}><option value="all">усі</option>{#each ELEMS as e (e)}<option value={e}>{ELEM_LABEL[e]}</option>{/each}</select></div>
          <div><span class="label">Патерн</span><select class="input !w-auto" bind:value={fPattern}><option value="all">усі</option><option value="random">випадкові</option><option value="sorted">відсортовані</option><option value="reversed">зворотні</option><option value="nearly_sorted">майже відсортовані</option><option value="mixed">змішані (сітка)</option></select></div>
          <div><span class="label">n</span><select class="input !w-auto" bind:value={fN}><option value="all">усі</option>{#each sliceNs as n (n)}<option value={String(n)}>{fmtInt(n)}</option>{/each}</select></div>
          <div><span class="label">Кардинальність</span><select class="input !w-auto" bind:value={fCard}><option value="all">усі</option>{#each sliceCards as k (k)}<option value={k}>{k === 'distinct' ? 'distinct' : 'k=' + k}</option>{/each}</select></div>
          <span class="text-xs text-zinc-500">у зрізі клітинок: {sliceCells.length} з {cells.length} (графіки «час» і «карта» мають власні вибірники груп)</span>
        </div>

        {#if resultView === 'summary'}
          <div>
            <h3 class="mb-2 text-sm font-semibold">Переможці за клітинками зрізу</h3>
            {#if !sliceCells.length}
              <p class="text-sm text-zinc-500">Жодної клітинки не відповідає фільтрам.</p>
            {:else}
              <ul class="grid gap-x-4 gap-y-1 text-sm sm:grid-cols-2">
                {#each sliceCells.slice(0, 60) as c (c.index)}
                  <li class="truncate" title={c.label}><span class="text-zinc-500">{c.label}:</span> <span class="font-medium">{winnerText(c)}</span></li>
                {/each}
              </ul>
              {#if sliceCells.length > 60}<p class="mt-1 text-xs text-zinc-500">Показано перші 60; звузь фільтри або переглянь «Сирі дані».</p>{/if}
            {/if}
          </div>
        {/if}

        <!-- час від n -->{#if resultView === 'time'}
        <div>
          <div class="mb-2 flex flex-wrap items-center gap-2">
            <h3 class="text-sm font-semibold">Час від n</h3>
            <select class="input !w-auto max-w-full" value={activeLine?.key} onchange={(e) => (lineSel = e.currentTarget.value)}>
              {#each lineGroups as g (g.key)}<option value={g.key}>{g.label}</option>{/each}
            </select>
            <select class="input !w-auto" bind:value={yMode}>
              <option value="median">повний час</option>
              <option value="per_elem">нс на елемент</option>
            </select>
          </div>
          {#if lineOption}
            <div class="h-[380px] w-full" data-chart="time" use:chart={lineOption}></div>
            <button class="btn mt-1" onclick={() => downloadChartPng('time', 'sortlab-time.png')}>PNG графіка</button>
            {#if activeLine && new Set(activeLine.cells.map((c) => c.spec.n)).size < 2}
              <p class="text-xs text-zinc-500">Для лінії потрібно щонайменше два розміри n в одному сімействі профілів.</p>
            {/if}
          {/if}
        </div>
        {/if}

        <!-- карта переможців -->
        {#if resultView === 'heatmap'}
        {#if heatOption}
          <div>
            <div class="mb-2 flex flex-wrap items-center gap-2">
              <h3 class="text-sm font-semibold">Карта переможців</h3>
              <select class="input !w-auto" value={activeHeat?.key} onchange={(e) => (heatSel = e.currentTarget.value)}>
                {#each heatGroups as g (g.key)}<option value={g.key}>{g.label}</option>{/each}
              </select>
              <span class="text-xs text-zinc-500">підпис: переможець і прискорення відносно бази; ≈ означає нічию</span>
            </div>
            <div class="h-[380px] w-full" data-chart="heatmap" use:chart={heatOption}></div>
            <button class="btn mt-1" onclick={() => downloadChartPng('heatmap', 'sortlab-heatmap.png')}>PNG графіка</button>
          </div>
        {:else}
          <p class="text-sm text-zinc-500">Карта переможців доступна, лише коли профілі утворюють сітку «кардинальність × відсортованість» (див. сценарій Q1 або режим «Сітка»).</p>
        {/if}
        {/if}

        {#if resultView === 'matrix'}
          <WinnerMatrix cells={sliceCells} algos={planAlgos} onSelect={(i) => { cellSel = i; resultView = 'cell'; }} />
        {/if}

        <!-- одна клітинка: розкид і лічильники -->
        {#if resultView === 'cell'}
          <CellDiagnostics cells={cells} active={activeCell} boxOption={boxOption} cmpOption={cmpOption} onSelect={(i) => (cellSel = i)} />
        {/if}

        <!-- таблиця -->{#if resultView === 'raw'}
        <div>
          <div class="mb-2 flex flex-wrap items-center gap-2">
            <h3 class="text-sm font-semibold">Таблиця ({fmtInt(view.length)} рядків)</h3>
            <input class="input !w-64" placeholder="Фільтр за назвою профілю" bind:value={filterText} />
            <select class="input !w-auto" bind:value={filterAlgo}>
              <option value="all">Усі алгоритми</option>
              {#each planAlgos as a (a)}<option value={a}>{ALGO_LABEL[a]}</option>{/each}
            </select>
          </div>
          <div class="overflow-auto rounded-lg border border-zinc-200 dark:border-zinc-800">
            <table class="w-full">
              <thead class="bg-zinc-50 dark:bg-zinc-800/50">
                <tr>
                  {#each COLS as c (c.key)}
                    <th class="th">
                      <button class="hover:underline" onclick={() => setSort(c.key)}>
                        {c.label}{sortKey === c.key ? (sortDir === 1 ? ' ▲' : ' ▼') : ''}
                      </button>
                    </th>
                  {/each}
                  <th class="th">95% CI медіани</th>
                  <th class="th">Вердикт</th>
                </tr>
              </thead>
              <tbody class="divide-y divide-zinc-100 dark:divide-zinc-800">
                {#each view.slice(0, rowLimit) as row (`${row.cell.index}-${row.r.algorithm}`)}
                  <tr class="hover:bg-zinc-50 dark:hover:bg-zinc-800/40">
                    <td class="td max-w-72 truncate" title={row.cell.label}>{row.cell.label}</td>
                    <td class="td">{fmtInt(row.cell.spec.n)}</td>
                    <td class="td">
                      <span class="mr-1.5 inline-block h-2 w-2 rounded-full" style="background:{ALGO_COLOR[row.r.algorithm]}"></span>{ALGO_LABEL[row.r.algorithm]}
                    </td>
                    {#if row.r.skipped}
                      <td class="td text-zinc-500" colspan="6" title={row.r.skipped}>пропущено: {row.r.skipped}</td>
                      <td class="td"></td>
                    {:else}
                      <td class="td">{fmtNs(row.r.time_ns?.median)}</td>
                      <td class="td">{fmtNum(row.r.comparisons_norm, 3)}</td>
                      <td class="td">{row.r.moves != null ? fmtInt(row.r.moves) : '—'}</td>
                      <td class="td">{row.r.speedup != null ? `×${fmtNum(row.r.speedup, 2)}` : '—'}</td>
                      <td class="td text-zinc-500">{row.r.time_ns ? `${fmtNs(row.r.time_ns.ci_low)} – ${fmtNs(row.r.time_ns.ci_high)}` : '—'}</td>
                    {/if}
                    <td class="td">
                      {#if row.mark === 'winner'}<span class="chip !bg-emerald-100 !text-emerald-800 dark:!bg-emerald-900/40 dark:!text-emerald-300">переможець</span>
                      {:else if row.mark === 'tie'}<span class="chip">нічия</span>{/if}
                    </td>
                  </tr>
                {/each}
              </tbody>
            </table>
          </div>
          {#if view.length > rowLimit}
            <button class="btn mt-2" onclick={() => (rowLimit += 200)}>Показати ще 200</button>
          {/if}
        </div>
        {/if}
      </div>
    {/if}
  </section>

  <!-- ───────────── Один запуск ───────────── -->
  <section class="space-y-4" class:hidden={tab !== 'sort'}>
    <div class="card">
      <h2 class="h2">Дані</h2>
      {@render specForm(sortDraft, sortFeat)}
    </div>
    <div class="card">
      <h2 class="h2">Запуск</h2>
      <div class="grid gap-3 sm:grid-cols-4">
        <div>
          <label class="label" for="salgo">Алгоритм</label>
          <select id="salgo" class="input" bind:value={sortAlgo}>
            {#each ALL_ALGOS as a (a)}<option value={a}>{ALGO_LABEL[a]}</option>{/each}
          </select>
        </div>
        <div>
          <label class="label" for="srep">Повторів</label>
          <input id="srep" class="input" type="number" min="1" max="200" bind:value={sortRepeats} />
        </div>
        <div>
          <label class="label" for="swarm">Прогрів</label>
          <input id="swarm" class="input" type="number" min="0" max="20" bind:value={sortWarmup} />
        </div>
        <div class="flex items-end">
          <button class="btn btn-primary" disabled={sortBusy || draftIssues(sortDraft).length > 0} onclick={runSort}>
            {sortBusy ? 'Виконую…' : 'Виконати'}
          </button>
        </div>
      </div>
      {#if sortError}<p class="mt-3 text-sm text-rose-500">{sortError}</p>{/if}

      {#if sortResult}
        {@const r = sortResult.result}
        <dl class="mt-4 grid grid-cols-2 gap-x-4 gap-y-2 text-sm sm:grid-cols-4">
          <div><dt class="label !mb-0">Медіана</dt><dd class="text-lg font-semibold">{fmtNs(r.time_ns?.median)}</dd></div>
          <div><dt class="label !mb-0">95% CI</dt><dd>{r.time_ns ? `${fmtNs(r.time_ns.ci_low)} – ${fmtNs(r.time_ns.ci_high)}` : '—'}</dd></div>
          <div><dt class="label !mb-0">IQR</dt><dd>{fmtNs(r.time_ns?.iqr)}</dd></div>
          <div><dt class="label !mb-0">нс на елемент</dt><dd>{fmtNum(r.ns_per_elem, 1)}</dd></div>
          <div><dt class="label !mb-0">Порівнянь</dt><dd>{fmtInt(r.comparisons)}</dd></div>
          <div><dt class="label !mb-0">cmp / (n·log₂n)</dt><dd>{fmtNum(r.comparisons_norm, 3)}</dd></div>
          <div><dt class="label !mb-0">Переміщень</dt><dd>{r.moves != null ? fmtInt(r.moves) : 'не рахуються'}</dd></div>
          <div><dt class="label !mb-0">Заміри, нс</dt><dd class="truncate" title={r.samples_ns.join(', ')}>{r.samples_ns.map((x) => fmtNum(x, 0)).join(' · ')}</dd></div>
        </dl>
        <dl class="mt-3 grid grid-cols-2 gap-x-4 gap-y-1 rounded-lg bg-zinc-50 p-3 text-sm sm:grid-cols-5 dark:bg-zinc-800/50">
          <div><dt class="label !mb-0">унікальних</dt><dd>{fmtInt(sortResult.features.distinct)} ({fmtPct(sortResult.features.distinct_ratio)})</dd></div>
          <div><dt class="label !mb-0">серій</dt><dd>{fmtInt(sortResult.features.runs)}</dd></div>
          <div><dt class="label !mb-0">впорядкованих пар</dt><dd>{fmtPct(sortResult.features.sorted_pair_ratio)}</dd></div>
          <div><dt class="label !mb-0">інверсій</dt><dd>{fmtInt(sortResult.features.inversions)}</dd></div>
          <div><dt class="label !mb-0">частка інверсій</dt><dd>{fmtPct(sortResult.features.inversion_ratio, 2)}</dd></div>
        </dl>
      {/if}
    </div>
  </section>

  <!-- ───────────── Транспорт ───────────── -->
  <section class="space-y-4" class:hidden={tab !== 'transport'}>
    <div class="card">
      <h2 class="h2">Дані</h2>
      <p class="mb-3 text-sm text-zinc-500">
        Сервер генерує набір і вимірює кодування та декодування в JSON і в бінарному форматі,
        а також час сортування для порівняння. Мережевий час сервер не міряє. Обмеження: набір до 32 МіБ у пам’яті.
      </p>
      {@render specForm(trDraft, trFeat)}
    </div>
    <div class="card">
      <h2 class="h2">Запуск</h2>
      <div class="grid gap-3 sm:grid-cols-4">
        <div>
          <label class="label" for="talgo">Алгоритм для порівняння</label>
          <select id="talgo" class="input" bind:value={trAlgo}>
            {#each ALL_ALGOS as a (a)}<option value={a}>{ALGO_LABEL[a]}</option>{/each}
          </select>
        </div>
        <div>
          <label class="label" for="trep">Повторів</label>
          <input id="trep" class="input" type="number" min="1" max="50" bind:value={trRepeats} />
        </div>
        <div class="flex items-end">
          <button class="btn btn-primary" disabled={trBusy || draftIssues(trDraft).length > 0} onclick={runTransport}>
            {trBusy ? 'Вимірюю…' : 'Виміряти'}
          </button>
        </div>
      </div>
      {#if trError}<p class="mt-3 text-sm text-rose-500">{trError}</p>{/if}

      {#if trResult}
        <div class="mt-4 grid gap-4 lg:grid-cols-2">
          {#if trOption}<div class="h-[340px] w-full" use:chart={trOption}></div>{/if}
          <div class="overflow-auto">
            <table class="w-full">
              <thead class="bg-zinc-50 dark:bg-zinc-800/50">
                <tr><th class="th"></th><th class="th">JSON</th><th class="th">Бінарний</th></tr>
              </thead>
              <tbody class="divide-y divide-zinc-100 dark:divide-zinc-800">
                <tr><td class="td">Розмір</td><td class="td">{fmtBytes(trResult.json.bytes)}</td><td class="td">{fmtBytes(trResult.binary.bytes)}</td></tr>
                <tr><td class="td">Байтів на елемент</td><td class="td">{fmtNum(trResult.json.bytes_per_elem, 1)}</td><td class="td">{fmtNum(trResult.binary.bytes_per_elem, 1)}</td></tr>
                <tr><td class="td">Кодування (медіана)</td><td class="td">{fmtNs(trResult.json.encode_ns_median)}</td><td class="td">{fmtNs(trResult.binary.encode_ns_median)}</td></tr>
                <tr><td class="td">Декодування (медіана)</td><td class="td">{fmtNs(trResult.json.decode_ns_median)}</td><td class="td">{fmtNs(trResult.binary.decode_ns_median)}</td></tr>
                <tr><td class="td">Сортування ({ALGO_LABEL[trResult.sort_algorithm]})</td><td class="td" colspan="2">{fmtNs(trResult.sort_median_ns)}</td></tr>
              </tbody>
            </table>
            <p class="mt-2 text-sm">
              JSON більший за бінарний формат у <b>{fmtNum(trResult.size_ratio_json_over_binary, 2)}</b> раза
              (n = {fmtInt(trResult.n)}, {ELEM_LABEL[trResult.elem]}).
            </p>
          </div>
        </div>
      {/if}
    </div>
  </section>
</div>
