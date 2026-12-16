//! Вимірювання: таймінг, лічильники, статистика, правило переможця.
//! Нічого про HTTP і файли.

use std::hint::black_box;
use std::time::Instant;

use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;
use serde::Serialize;

use crate::data::{AnyData, DataFeatures, DataSpec, Keyed};
use crate::sort::{keys_match, Algo, CountProbe, NoProbe};

pub const DEFAULT_REPEATS: usize = 15;
pub const DEFAULT_WARMUP: usize = 3;
pub const MAX_REPEATS: usize = 200;
pub const MAX_WARMUP: usize = 20;
const BOOT_ITERS: usize = 2000;
const BOOT_SEED: u64 = 0x5EED_B007;

#[derive(Clone, Copy, Debug, Serialize)]
pub struct RunOpts {
    pub repeats: usize,
    pub warmup: usize,
    /// Алгоритм, відносно якого рахується прискорення.
    pub baseline: Algo,
}

impl Default for RunOpts {
    fn default() -> Self {
        RunOpts {
            repeats: DEFAULT_REPEATS,
            warmup: DEFAULT_WARMUP,
            baseline: Algo::Merge,
        }
    }
}

impl RunOpts {
    pub fn new(
        repeats: Option<usize>,
        warmup: Option<usize>,
        baseline: Option<Algo>,
    ) -> Result<Self, String> {
        let repeats = repeats.unwrap_or(DEFAULT_REPEATS);
        let warmup = warmup.unwrap_or(DEFAULT_WARMUP);
        if repeats == 0 || repeats > MAX_REPEATS {
            return Err(format!("repeats must be in 1..={MAX_REPEATS}"));
        }
        if warmup > MAX_WARMUP {
            return Err(format!("warmup must be in 0..={MAX_WARMUP}"));
        }
        Ok(RunOpts {
            repeats,
            warmup,
            baseline: baseline.unwrap_or(Algo::Merge),
        })
    }
}

// ───────────────────────────── статистика ─────────────────────────────

/// Лінійно інтерполований квантиль відсортованого масиву.
pub fn quantile(sorted: &[f64], q: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let pos = q.clamp(0.0, 1.0) * (sorted.len() - 1) as f64;
    let lo = pos.floor() as usize;
    let hi = pos.ceil() as usize;
    sorted[lo] + (sorted[hi] - sorted[lo]) * (pos - lo as f64)
}

pub fn median(samples: &[f64]) -> f64 {
    let mut v = samples.to_vec();
    median_in_place(&mut v)
}

fn median_in_place(buf: &mut [f64]) -> f64 {
    buf.sort_by(|a, b| a.total_cmp(b));
    quantile(buf, 0.5)
}

/// 95% bootstrap-інтервал медіани (детермінований: фіксований seed).
pub fn bootstrap_median_ci(samples: &[f64]) -> (f64, f64) {
    match samples.len() {
        0 => return (0.0, 0.0),
        1 => return (samples[0], samples[0]),
        _ => {}
    }
    let mut rng = ChaCha8Rng::seed_from_u64(BOOT_SEED);
    let mut buf = vec![0.0; samples.len()];
    let mut medians = Vec::with_capacity(BOOT_ITERS);
    for _ in 0..BOOT_ITERS {
        for b in buf.iter_mut() {
            *b = samples[rng.gen_range(0..samples.len())];
        }
        medians.push(median_in_place(&mut buf));
    }
    medians.sort_by(|a, b| a.total_cmp(b));
    (quantile(&medians, 0.025), quantile(&medians, 0.975))
}

/// 95% bootstrap-інтервал відношення медіан `num / den`.
pub fn bootstrap_ratio_ci(num: &[f64], den: &[f64]) -> (f64, f64) {
    if num.is_empty() || den.is_empty() {
        return (0.0, 0.0);
    }
    let mut rng = ChaCha8Rng::seed_from_u64(BOOT_SEED);
    let mut bn = vec![0.0; num.len()];
    let mut bd = vec![0.0; den.len()];
    let mut ratios = Vec::with_capacity(BOOT_ITERS);
    for _ in 0..BOOT_ITERS {
        for b in bn.iter_mut() {
            *b = num[rng.gen_range(0..num.len())];
        }
        for b in bd.iter_mut() {
            *b = den[rng.gen_range(0..den.len())];
        }
        let d = median_in_place(&mut bd);
        let n = median_in_place(&mut bn);
        ratios.push(if d > 0.0 { n / d } else { f64::INFINITY });
    }
    ratios.sort_by(|a, b| a.total_cmp(b));
    (quantile(&ratios, 0.025), quantile(&ratios, 0.975))
}

#[derive(Clone, Debug, Serialize)]
pub struct Summary {
    pub count: usize,
    pub median: f64,
    pub q1: f64,
    pub q3: f64,
    pub iqr: f64,
    pub min: f64,
    pub max: f64,
    pub ci_low: f64,
    pub ci_high: f64,
}

pub fn summarize(samples: &[f64]) -> Summary {
    if samples.is_empty() {
        return Summary {
            count: 0,
            median: 0.0,
            q1: 0.0,
            q3: 0.0,
            iqr: 0.0,
            min: 0.0,
            max: 0.0,
            ci_low: 0.0,
            ci_high: 0.0,
        };
    }
    let mut s = samples.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    let q1 = quantile(&s, 0.25);
    let q3 = quantile(&s, 0.75);
    let (ci_low, ci_high) = bootstrap_median_ci(samples);
    Summary {
        count: s.len(),
        median: quantile(&s, 0.5),
        q1,
        q3,
        iqr: q3 - q1,
        min: s[0],
        max: s[s.len() - 1],
        ci_low,
        ci_high,
    }
}

/// `comparisons / (n · log2 n)`, лише для `n >= 2`.
pub fn norm_comparisons(comparisons: u64, n: usize) -> Option<f64> {
    if n < 2 {
        None
    } else {
        Some(comparisons as f64 / (n as f64 * (n as f64).log2()))
    }
}

// ───────────────────────────── результати ─────────────────────────────

#[derive(Clone, Debug, Serialize)]
pub struct AlgoResult {
    pub algorithm: Algo,
    /// Причина, чому алгоритм не міряли.
    pub skipped: Option<String>,
    pub time_ns: Option<Summary>,
    pub ns_per_elem: Option<f64>,
    pub samples_ns: Vec<f64>,
    pub comparisons: Option<u64>,
    pub comparisons_norm: Option<f64>,
    pub moves: Option<u64>,
    /// `медіана(baseline) / медіана(алгоритм)`: > 1 означає швидше за baseline.
    pub speedup: Option<f64>,
    pub speedup_ci: Option<(f64, f64)>,
}

impl AlgoResult {
    pub fn new(algorithm: Algo) -> Self {
        AlgoResult {
            algorithm,
            skipped: None,
            time_ns: None,
            ns_per_elem: None,
            samples_ns: Vec::new(),
            comparisons: None,
            comparisons_norm: None,
            moves: None,
            speedup: None,
            speedup_ci: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Winner,
    Tie,
}

#[derive(Clone, Debug, Serialize)]
pub struct Verdict {
    pub outcome: Outcome,
    /// Один алгоритм при `Winner`; усі, чиї інтервали перетинаються з найкращим, при `Tie`.
    pub algorithms: Vec<Algo>,
}

/// Переможець — найменша медіана, але лише якщо її 95% CI не перетинається
/// з CI другого місця. Інакше «нічия» між усіма, чиї CI перетинаються з найкращим.
pub fn pick_winner(results: &[AlgoResult]) -> Option<Verdict> {
    let mut timed: Vec<(Algo, &Summary)> = results
        .iter()
        .filter_map(|r| r.time_ns.as_ref().map(|t| (r.algorithm, t)))
        .collect();
    if timed.is_empty() {
        return None;
    }
    timed.sort_by(|a, b| a.1.median.total_cmp(&b.1.median));
    let (best, best_s) = timed[0];
    if timed.len() == 1 || best_s.ci_high < timed[1].1.ci_low {
        return Some(Verdict {
            outcome: Outcome::Winner,
            algorithms: vec![best],
        });
    }
    let algorithms = timed
        .iter()
        .filter(|(_, s)| s.ci_low <= best_s.ci_high)
        .map(|(a, _)| *a)
        .collect();
    Some(Verdict {
        outcome: Outcome::Tie,
        algorithms,
    })
}

#[derive(Clone, Debug, Serialize)]
pub struct CellResult {
    pub spec: DataSpec,
    pub features: DataFeatures,
    pub baseline: Algo,
    pub results: Vec<AlgoResult>,
    pub verdict: Option<Verdict>,
}

// ───────────────────────────── вимірювання ─────────────────────────────

/// Час сортування (нс) для `repeats` запусків. Клонування масиву поза таймером;
/// вхід і вихід позначені `black_box`, щоб компілятор не прибрав сортування.
pub fn time_sort<T: Keyed>(algo: Algo, template: &[T], warmup: usize, repeats: usize) -> Vec<f64> {
    for _ in 0..warmup {
        let mut d = black_box(template.to_vec());
        algo.sort(&mut d, &mut NoProbe);
        black_box(&d);
    }
    let mut out = Vec::with_capacity(repeats);
    for _ in 0..repeats {
        let mut d = black_box(template.to_vec());
        let start = Instant::now();
        algo.sort(&mut d, &mut NoProbe);
        let elapsed = start.elapsed();
        black_box(&d);
        out.push(elapsed.as_nanos() as f64);
    }
    out
}

fn measure<T: Keyed>(
    algo: Algo,
    data: &[T],
    reference: &[u32],
    opts: &RunOpts,
) -> (AlgoResult, Option<Vec<T>>) {
    let n = data.len();
    let mut res = AlgoResult::new(algo);

    if let Some(max) = algo.max_n() {
        if n > max {
            res.skipped = Some(format!(
                "n = {n} exceeds the limit {max} for {}",
                algo.name()
            ));
            return (res, None);
        }
    }

    // 1) прогін з лічильниками + перевірка коректності (не для таймінгу)
    let mut work = data.to_vec();
    let mut probe = CountProbe::default();
    algo.sort(&mut work, &mut probe);
    if !keys_match(&work, reference) {
        res.skipped = Some("result differs from the reference order".to_string());
        return (res, None);
    }
    res.comparisons = Some(probe.comparisons);
    res.comparisons_norm = norm_comparisons(probe.comparisons, n);
    if algo.counts_moves() {
        res.moves = Some(probe.moves);
    }

    // 2) прогони без лічильників для часу
    let samples = time_sort(algo, data, opts.warmup, opts.repeats);
    let summary = summarize(&samples);
    res.ns_per_elem = Some(summary.median / n as f64);
    res.time_ns = Some(summary);
    res.samples_ns = samples;
    (res, Some(work))
}

/// Вимірює один алгоритм на наборі будь-якого типу. Повертає також відсортований набір.
pub fn measure_any(
    data: &AnyData,
    algo: Algo,
    reference: &[u32],
    opts: &RunOpts,
) -> (AlgoResult, Option<AnyData>) {
    match data {
        AnyData::U32(v) => {
            let (r, s) = measure(algo, v, reference, opts);
            (r, s.map(AnyData::U32))
        }
        AnyData::Pair(v) => {
            let (r, s) = measure(algo, v, reference, opts);
            (r, s.map(AnyData::Pair))
        }
        AnyData::Record(v) => {
            let (r, s) = measure(algo, v, reference, opts);
            (r, s.map(AnyData::Record))
        }
    }
}

fn fill_speedups(results: &mut [AlgoResult], baseline: Algo) {
    let base: Option<Vec<f64>> = results
        .iter()
        .find(|r| r.algorithm == baseline && r.time_ns.is_some())
        .map(|r| r.samples_ns.clone());
    let Some(base) = base else { return };
    let base_median = median(&base);
    for r in results.iter_mut() {
        let own = r.time_ns.as_ref().map(|t| t.median);
        if let Some(m) = own {
            if m > 0.0 {
                r.speedup = Some(base_median / m);
                r.speedup_ci = Some(bootstrap_ratio_ci(&base, &r.samples_ns));
            }
        }
    }
}

/// Одна «клітинка» експерименту: профіль даних × набір алгоритмів.
pub fn run_cell(spec: &DataSpec, algos: &[Algo], opts: &RunOpts) -> CellResult {
    let data = AnyData::generate(spec);
    let features = data.features();
    let reference = {
        let mut k = data.keys();
        k.sort_unstable();
        k
    };

    let mut results: Vec<AlgoResult> = algos
        .iter()
        .map(|&a| measure_any(&data, a, &reference, opts).0)
        .collect();
    fill_speedups(&mut results, opts.baseline);
    let verdict = pick_winner(&results);

    CellResult {
        spec: spec.clone(),
        features,
        baseline: opts.baseline,
        results,
        verdict,
    }
}

// ───────────────────────────── тести ─────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{default_segments, ElemType, Pattern, Segment};

    fn timed(algo: Algo, samples: &[f64]) -> AlgoResult {
        let mut r = AlgoResult::new(algo);
        r.time_ns = Some(summarize(samples));
        r.samples_ns = samples.to_vec();
        r
    }

    fn small_spec(n: usize) -> DataSpec {
        DataSpec {
            elem: ElemType::U32,
            n,
            segments: default_segments(),
            cardinality: None,
            perturbation_ratio: 0.01,
            seed: 11,
        }
    }

    #[test]
    fn median_and_quantiles() {
        assert_eq!(median(&[3.0, 1.0, 2.0]), 2.0);
        assert_eq!(median(&[1.0, 2.0, 3.0, 4.0]), 2.5);
        let s = summarize(&[1.0, 2.0, 3.0, 4.0, 5.0]);
        assert_eq!(s.median, 3.0);
        assert_eq!(s.q1, 2.0);
        assert_eq!(s.q3, 4.0);
        assert_eq!(s.iqr, 2.0);
        assert_eq!((s.min, s.max), (1.0, 5.0));
    }

    #[test]
    fn bootstrap_is_deterministic_and_brackets_the_median() {
        let s: Vec<f64> = (0..15).map(|i| 100.0 + (i % 5) as f64).collect();
        let a = bootstrap_median_ci(&s);
        let b = bootstrap_median_ci(&s);
        assert_eq!(a, b);
        let m = median(&s);
        assert!(a.0 <= m && m <= a.1);
    }

    #[test]
    fn clear_difference_gives_a_winner() {
        let fast: Vec<f64> = (0..15).map(|i| 100.0 + (i % 3) as f64).collect();
        let slow: Vec<f64> = (0..15).map(|i| 200.0 + (i % 3) as f64).collect();
        let v = pick_winner(&[timed(Algo::Merge, &slow), timed(Algo::Heap, &fast)]).unwrap();
        assert_eq!(v.outcome, Outcome::Winner);
        assert_eq!(v.algorithms, vec![Algo::Heap]);
    }

    #[test]
    fn overlapping_samples_give_a_tie() {
        let s: Vec<f64> = (0..15).map(|i| 100.0 + (i % 7) as f64).collect();
        let v = pick_winner(&[timed(Algo::Merge, &s), timed(Algo::Heap, &s)]).unwrap();
        assert_eq!(v.outcome, Outcome::Tie);
        assert_eq!(v.algorithms.len(), 2);
    }

    #[test]
    fn no_timed_results_gives_no_verdict() {
        assert!(pick_winner(&[AlgoResult::new(Algo::Merge)]).is_none());
    }

    #[test]
    fn normalized_comparisons() {
        assert_eq!(norm_comparisons(10, 1), None);
        assert_eq!(norm_comparisons(8, 2), Some(4.0));
    }

    #[test]
    fn run_opts_validation() {
        assert!(RunOpts::new(Some(0), None, None).is_err());
        assert!(RunOpts::new(Some(MAX_REPEATS + 1), None, None).is_err());
        assert!(RunOpts::new(None, Some(MAX_WARMUP + 1), None).is_err());
        assert!(RunOpts::new(None, None, None).is_ok());
    }

    #[test]
    fn time_sort_returns_one_sample_per_repeat() {
        let data: Vec<u32> = (0..1000).rev().collect();
        assert_eq!(time_sort(Algo::Merge, &data, 1, 4).len(), 4);
    }

    #[test]
    fn run_cell_on_random_data() {
        let opts = RunOpts::new(Some(3), Some(1), None).unwrap();
        let cell = run_cell(&small_spec(500), &Algo::ALL, &opts);
        assert_eq!(cell.features.n, 500);
        assert_eq!(cell.results.len(), Algo::ALL.len());
        assert!(cell.verdict.is_some());
        for r in &cell.results {
            assert!(r.skipped.is_none(), "{:?}", r.algorithm);
            if r.algorithm == Algo::Radix {
                // не-компараторне сортування: порівнянь немає взагалі
                assert_eq!(r.comparisons, Some(0));
                assert_eq!(r.moves, Some(4 * 500));
            } else {
                assert!(r.comparisons.unwrap() > 0);
            }
            assert_eq!(r.samples_ns.len(), 3);
        }
        let merge = cell
            .results
            .iter()
            .find(|r| r.algorithm == Algo::Merge)
            .unwrap();
        let norm = merge.comparisons_norm.unwrap();
        assert!(norm > 0.5 && norm < 1.2, "norm = {norm}");
        let baseline = cell
            .results
            .iter()
            .find(|r| r.algorithm == Algo::StdUnstable)
            .unwrap();
        assert!(baseline.speedup.is_some());
        assert!(cell.results.iter().all(|r| r.speedup_ci.is_some()));
    }

    #[test]
    fn insertion_is_skipped_for_large_n() {
        let opts = RunOpts::new(Some(1), Some(0), None).unwrap();
        let mut spec = small_spec(60_000);
        spec.segments = vec![Segment {
            pattern: Pattern::Sorted,
            fraction: 1.0,
            run_length: None,
        }];
        let cell = run_cell(&spec, &[Algo::Insertion], &opts);
        assert!(cell.results[0].skipped.is_some());
        assert!(cell.verdict.is_none());
    }
}
