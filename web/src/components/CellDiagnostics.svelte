<script lang="ts">
  import { chart, fmtInt, fmtPct, sortedPct } from '../lib';
  import type { CellResult, ChartOption } from '../lib';

  let { cells, active, boxOption, cmpOption, onSelect }: {
    cells: CellResult[];
    active: CellResult | undefined;
    boxOption: ChartOption | null;
    cmpOption: ChartOption | null;
    onSelect: (index: number) => void;
  } = $props();
</script>

<div class="mb-2 flex flex-wrap items-center gap-2">
  <h3 class="text-sm font-semibold">Розкид замірів і лічильники для профілю</h3>
  <select class="input !w-auto max-w-full" value={active?.index} onchange={(e) => onSelect(Number(e.currentTarget.value))}>
    {#each cells as c (c.index)}<option value={c.index}>{c.label}</option>{/each}
  </select>
</div>
{#if active}
  {@const sp = active.spec}
  {@const ft = active.features}
  <dl class="mb-3 grid grid-cols-2 gap-x-4 gap-y-1 rounded-lg bg-zinc-50 p-3 text-sm sm:grid-cols-4 dark:bg-zinc-800/50">
    <div><dt class="label !mb-0">задано: ключі</dt><dd>{sp.cardinality != null ? `k = ${fmtInt(sp.cardinality)}` : 'унікальні'}</dd></div>
    <div><dt class="label !mb-0">досягнуто: унікальних</dt><dd>{fmtInt(ft.distinct)} ({fmtPct(ft.distinct_ratio)})</dd></div>
    <div><dt class="label !mb-0">задано: відсортовано</dt><dd>{sortedPct(active)}%</dd></div>
    <div><dt class="label !mb-0">досягнуто: впорядк. пар / серій</dt><dd>{fmtPct(ft.sorted_pair_ratio)} / {fmtInt(ft.runs)}</dd></div>
    <div><dt class="label !mb-0">інверсій</dt><dd>{fmtInt(ft.inversions)} ({fmtPct(ft.inversion_ratio, 2)})</dd></div>
    <div><dt class="label !mb-0">seed</dt><dd>{sp.seed}</dd></div>
  </dl>
{/if}
<div class="grid gap-4 lg:grid-cols-2">
  {#if boxOption}<div class="h-[320px] w-full" data-chart="box" use:chart={boxOption}></div>{/if}
  {#if cmpOption}<div class="h-[320px] w-full" data-chart="cmp" use:chart={cmpOption}></div>{/if}
</div>
{#if active && !boxOption && !cmpOption}
  <p class="text-sm text-zinc-500">Для цієї клітинки немає виміряних алгоритмів (усі пропущено).</p>
{/if}
