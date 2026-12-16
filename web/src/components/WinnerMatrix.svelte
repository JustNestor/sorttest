<script lang="ts">
  import { ALGO_COLOR, ALGO_LABEL, fmtInt, fmtNs } from '../lib';
  import type { Algo, CellResult } from '../lib';

  let { cells, algos, onSelect }: {
    cells: CellResult[];
    algos: Algo[];
    onSelect: (cellIndex: number) => void;
  } = $props();

  const mark = (c: CellResult, a: Algo) => {
    const v = c.verdict;
    if (!v || !v.algorithms.includes(a)) return '';
    return v.outcome;
  };
</script>

{#if cells.length === 0}
  <p class="text-sm text-zinc-500">Жодної клітинки не відповідає вибраному зрізу.</p>
{:else if cells.length > 60}
  <p class="text-sm text-zinc-500">
    Занадто багато клітинок для матриці ({cells.length}). Звузь зріз фільтрами вище
    (напр., один тип елемента і один n) або дивись «Сирі дані».
  </p>
{:else}
  <div class="overflow-auto rounded-lg border border-zinc-200 dark:border-zinc-800">
    <table class="w-full">
      <thead class="bg-zinc-50 dark:bg-zinc-800/50">
        <tr>
          <th class="th">Профіль</th>
          <th class="th">n</th>
          {#each algos as a (a)}
            <th class="th">
              <span class="mr-1.5 inline-block h-2 w-2 rounded-full" style="background:{ALGO_COLOR[a]}"></span>{ALGO_LABEL[a]}
            </th>
          {/each}
        </tr>
      </thead>
      <tbody class="divide-y divide-zinc-100 dark:divide-zinc-800">
        {#each cells as c (c.index)}
          <tr class="hover:bg-zinc-50 dark:hover:bg-zinc-800/40">
            <th class="td max-w-72 truncate text-left font-normal" title={c.label}>{c.label}</th>
            <td class="td">{fmtInt(c.spec.n)}</td>
            {#each algos as a (a)}
              {@const r = c.results.find((x) => x.algorithm === a)}
              {@const m = mark(c, a)}
              <td
                class="td cursor-pointer {m === 'winner' ? '!bg-emerald-100 font-semibold dark:!bg-emerald-900/40' : ''} {m === 'tie' ? 'bg-zinc-100 dark:bg-zinc-800' : ''}"
                title={r?.skipped ?? (r?.time_ns ? `медіана ${fmtNs(r.time_ns.median)}, 95% CI ${fmtNs(r.time_ns.ci_low)} – ${fmtNs(r.time_ns.ci_high)}` : '')}
                onclick={() => onSelect(c.index)}
              >
                {#if !r || r.skipped}
                  <span class="text-zinc-400" title={r?.skipped}>пропущено</span>
                {:else}
                  ×{r.speedup != null ? r.speedup.toFixed(2) : '—'}
                  {#if m === 'winner'}<span class="ml-1" title="переможець">🏆</span>{/if}
                  {#if m === 'tie'}<span class="ml-1 text-zinc-500" title="нічия">≈</span>{/if}
                  <span class="block text-xs font-normal text-zinc-500">{fmtNs(r.time_ns?.median)}</span>
                {/if}
              </td>
            {/each}
          </tr>
        {/each}
      </tbody>
    </table>
  </div>
  <p class="mt-2 text-xs text-zinc-500">
    Клітинка: прискорення відносно бази (×) і медіана; 🏆 — переможець, ≈ — нічия. Клік відкриває діагностику клітинки.
  </p>
{/if}
