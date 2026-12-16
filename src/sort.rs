//! Алгоритми сортування, інструментування (`Probe`) і реєстр алгоритмів.
//!
//! Усі власні реалізації узагальнені за `Probe`: з `NoProbe` компілятор повністю
//! вбудовує порівняння (нульові накладні витрати, для таймінгу), а з `CountProbe`
//! рахуються порівняння і переміщення (окремий прогін).

use std::cmp::Ordering;

use serde::{Deserialize, Serialize};

use crate::data::Keyed;

/// Insertion sort квадратичний, тому на великих n його не запускаємо.
pub const INSERTION_MAX_N: usize = 50_000;
/// Відрізки не довші за це значення quicksort досортовує вставками.
const QUICK_CUTOFF: usize = 24;

pub trait Probe {
    fn less<T: Keyed>(&mut self, a: &T, b: &T) -> bool;
    fn cmp<T: Keyed>(&mut self, a: &T, b: &T) -> Ordering;
    /// Кількість записів елементів (своп = 2).
    fn moved(&mut self, n: u64);
}

/// Без лічильників: використовується для вимірювання часу.
pub struct NoProbe;

impl Probe for NoProbe {
    #[inline(always)]
    fn less<T: Keyed>(&mut self, a: &T, b: &T) -> bool {
        a.key() < b.key()
    }
    #[inline(always)]
    fn cmp<T: Keyed>(&mut self, a: &T, b: &T) -> Ordering {
        a.key().cmp(&b.key())
    }
    #[inline(always)]
    fn moved(&mut self, _n: u64) {}
}

/// Рахує порівняння та переміщення.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CountProbe {
    pub comparisons: u64,
    pub moves: u64,
}

impl Probe for CountProbe {
    fn less<T: Keyed>(&mut self, a: &T, b: &T) -> bool {
        self.comparisons += 1;
        a.key() < b.key()
    }
    fn cmp<T: Keyed>(&mut self, a: &T, b: &T) -> Ordering {
        self.comparisons += 1;
        a.key().cmp(&b.key())
    }
    fn moved(&mut self, n: u64) {
        self.moves += n;
    }
}

// ───────────────────────────── реєстр ─────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Algo {
    Insertion,
    Merge,
    Quick,
    Heap,
    Radix,
    StdUnstable,
    StdStable,
}

impl Algo {
    pub const ALL: [Algo; 7] = [
        Algo::Insertion,
        Algo::Merge,
        Algo::Quick,
        Algo::Heap,
        Algo::Radix,
        Algo::StdUnstable,
        Algo::StdStable,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Algo::Insertion => "insertion",
            Algo::Merge => "merge",
            Algo::Quick => "quick",
            Algo::Heap => "heap",
            Algo::Radix => "radix",
            Algo::StdUnstable => "std_unstable",
            Algo::StdStable => "std_stable",
        }
    }

    pub fn stable(self) -> bool {
        matches!(
            self,
            Algo::Insertion | Algo::Merge | Algo::Radix | Algo::StdStable
        )
    }

    /// Теоретична додаткова пам'ять (для таблиці в тексті; не вимірюється).
    pub fn extra_memory(self) -> &'static str {
        match self {
            Algo::Insertion | Algo::Heap => "O(1)",
            Algo::Quick | Algo::StdUnstable => "O(log n)",
            Algo::Merge | Algo::Radix | Algo::StdStable => "O(n)",
        }
    }

    /// Чи можна порахувати переміщення (для обгорток std — ні).
    pub fn counts_moves(self) -> bool {
        !matches!(self, Algo::StdUnstable | Algo::StdStable)
    }

    pub fn max_n(self) -> Option<usize> {
        match self {
            Algo::Insertion => Some(INSERTION_MAX_N),
            _ => None,
        }
    }

    pub fn sort<T: Keyed, P: Probe>(self, v: &mut [T], p: &mut P) {
        match self {
            Algo::Insertion => insertion(v, p),
            Algo::Merge => merge_sort(v, p),
            Algo::Quick => quicksort(v, p),
            Algo::Heap => heapsort(v, p),
            Algo::Radix => radix_sort(v, p),
            Algo::StdUnstable => v.sort_unstable_by(|a, b| Probe::cmp(&mut *p, a, b)),
            Algo::StdStable => v.sort_by(|a, b| Probe::cmp(&mut *p, a, b)),
        }
    }
}

/// Перевіряє, що ключі результату збігаються з еталонним відсортованим масивом ключів.
pub fn keys_match<T: Keyed>(result: &[T], reference: &[u32]) -> bool {
    result.len() == reference.len()
        && result
            .iter()
            .zip(reference.iter())
            .all(|(x, &k)| x.key() == k)
}

// ───────────────────────────── insertion sort ─────────────────────────────

fn insertion<T: Keyed, P: Probe>(v: &mut [T], p: &mut P) {
    for i in 1..v.len() {
        let x = v[i];
        p.moved(1);
        let mut j = i;
        while j > 0 && p.less(&x, &v[j - 1]) {
            v[j] = v[j - 1];
            p.moved(1);
            j -= 1;
        }
        v[j] = x;
        p.moved(1);
    }
}

// ───────────────────────────── merge sort ─────────────────────────────

/// Top-down merge sort. Буфер на n/2 елементів використовується повторно;
/// стабільний (при рівності береться лівий елемент).
fn merge_sort<T: Keyed, P: Probe>(v: &mut [T], p: &mut P) {
    let n = v.len();
    if n < 2 {
        return;
    }
    let mut buf: Vec<T> = v[..n / 2].to_vec();
    ms(v, &mut buf, p);
}

fn ms<T: Keyed, P: Probe>(v: &mut [T], buf: &mut [T], p: &mut P) {
    let n = v.len();
    if n < 2 {
        return;
    }
    let mid = n / 2;
    {
        let (l, r) = v.split_at_mut(mid);
        ms(l, buf, p);
        ms(r, buf, p);
    }
    buf[..mid].copy_from_slice(&v[..mid]);
    p.moved(mid as u64);

    let (mut i, mut j, mut k) = (0usize, mid, 0usize);
    while i < mid && j < n {
        if p.less(&v[j], &buf[i]) {
            v[k] = v[j];
            j += 1;
        } else {
            v[k] = buf[i];
            i += 1;
        }
        p.moved(1);
        k += 1;
    }
    while i < mid {
        v[k] = buf[i];
        i += 1;
        k += 1;
        p.moved(1);
    }
    // залишок правої половини вже на своєму місці
}

// ───────────────────────────── quicksort ─────────────────────────────

/// Median-of-3, розбиття Хоара, рекурсія по меншій частині (стек O(log n)),
/// малі відрізки досортовуються вставками.
fn quicksort<T: Keyed, P: Probe>(v: &mut [T], p: &mut P) {
    let mut v = v;
    loop {
        let n = v.len();
        if n <= QUICK_CUTOFF {
            insertion(v, p);
            return;
        }

        // впорядковуємо v[0] <= v[mid] <= v[n-1]; опорний — v[mid]
        let mid = n / 2;
        if p.less(&v[mid], &v[0]) {
            v.swap(mid, 0);
            p.moved(2);
        }
        if p.less(&v[n - 1], &v[0]) {
            v.swap(n - 1, 0);
            p.moved(2);
        }
        if p.less(&v[n - 1], &v[mid]) {
            v.swap(n - 1, mid);
            p.moved(2);
        }
        let pivot = v[mid];

        let mut i: isize = -1;
        let mut j: isize = n as isize;
        loop {
            loop {
                i += 1;
                if !p.less(&v[i as usize], &pivot) {
                    break;
                }
            }
            loop {
                j -= 1;
                if !p.less(&pivot, &v[j as usize]) {
                    break;
                }
            }
            if i >= j {
                break;
            }
            v.swap(i as usize, j as usize);
            p.moved(2);
        }

        let split = (j + 1) as usize;
        let tmp = std::mem::take(&mut v);
        let (left, right) = tmp.split_at_mut(split);
        if left.len() < right.len() {
            quicksort(left, p);
            v = right;
        } else {
            quicksort(right, p);
            v = left;
        }
    }
}

// ───────────────────────────── heapsort ─────────────────────────────

fn sift_down<T: Keyed, P: Probe>(v: &mut [T], mut root: usize, end: usize, p: &mut P) {
    loop {
        let mut child = 2 * root + 1;
        if child >= end {
            break;
        }
        if child + 1 < end && p.less(&v[child], &v[child + 1]) {
            child += 1;
        }
        if p.less(&v[root], &v[child]) {
            v.swap(root, child);
            p.moved(2);
            root = child;
        } else {
            break;
        }
    }
}

fn heapsort<T: Keyed, P: Probe>(v: &mut [T], p: &mut P) {
    let n = v.len();
    if n < 2 {
        return;
    }
    for start in (0..n / 2).rev() {
        sift_down(v, start, n, p);
    }
    for end in (1..n).rev() {
        v.swap(0, end);
        p.moved(2);
        sift_down(v, 0, end, p);
    }
}

// ───────────────────────────── radix sort ─────────────────────────────

/// LSD radix за байтами ключа: 4 стабільні проходи по 8 біт, без жодного
/// порівняння (`comparisons` лишається 0 — це не-компараторне сортування).
/// Буфер на n елементів; 4 проходи ping-pong завершуються у вихідному масиві.
fn radix_sort<T: Keyed, P: Probe>(v: &mut [T], p: &mut P) {
    let n = v.len();
    if n < 2 {
        return;
    }
    let mut buf: Vec<T> = v.to_vec();
    let mut src: &mut [T] = v;
    let mut dst: &mut [T] = &mut buf;
    for shift in [0_u32, 8, 16, 24] {
        let mut count = [0usize; 256];
        for x in src.iter() {
            count[((x.key() >> shift) & 0xFF) as usize] += 1;
        }
        let mut pos = 0usize;
        for c in count.iter_mut() {
            let t = *c;
            *c = pos;
            pos += t;
        }
        for x in src.iter() {
            let b = ((x.key() >> shift) & 0xFF) as usize;
            dst[count[b]] = *x;
            count[b] += 1;
        }
        p.moved(n as u64);
        std::mem::swap(&mut src, &mut dst);
    }
    // після парної кількості проходів результат знову в `v` (src вказує туди)
    debug_assert!(std::ptr::eq(src.as_ptr(), v.as_ptr()));
}

// ───────────────────────────── тести ─────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn lcg(seed: u64, n: usize, modulo: u32) -> Vec<u32> {
        let mut s = seed;
        (0..n)
            .map(|_| {
                s = s
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                ((s >> 33) as u32) % modulo
            })
            .collect()
    }

    fn inputs() -> Vec<(&'static str, Vec<u32>)> {
        vec![
            ("empty", vec![]),
            ("single", vec![7]),
            ("two", vec![2, 1]),
            ("sorted", (0..3000).collect()),
            ("reversed", (0..3000).rev().collect()),
            ("all_equal", vec![5; 2000]),
            ("few_distinct", lcg(3, 4000, 10)),
            ("random", lcg(1, 5000, u32::MAX)),
            ("organ_pipe", (0..1500).chain((0..1500).rev()).collect()),
        ]
    }

    #[test]
    fn every_algorithm_sorts_every_input() {
        for algo in Algo::ALL {
            for (name, data) in inputs() {
                let mut got = data.clone();
                algo.sort(&mut got, &mut NoProbe);
                let mut expected = data;
                expected.sort_unstable();
                assert_eq!(got, expected, "{} on {name}", algo.name());
            }
        }
    }

    #[test]
    fn counted_run_gives_the_same_result() {
        for algo in Algo::ALL {
            let data = lcg(9, 3000, 1000);
            let mut a = data.clone();
            let mut b = data;
            algo.sort(&mut a, &mut NoProbe);
            algo.sort(&mut b, &mut CountProbe::default());
            assert_eq!(a, b, "{}", algo.name());
        }
    }

    #[test]
    fn counters_are_deterministic() {
        for algo in Algo::ALL {
            let run = || {
                let mut d = lcg(1, 3000, 1000);
                let mut p = CountProbe::default();
                algo.sort(&mut d, &mut p);
                p
            };
            assert_eq!(run(), run(), "{}", algo.name());
        }
    }

    #[test]
    fn stable_algorithms_are_stable() {
        for algo in Algo::ALL.into_iter().filter(|a| a.stable()) {
            let mut data: Vec<(u32, u64)> =
                (0..2000u64).map(|i| ((i * 7919 % 13) as u32, i)).collect();
            algo.sort(&mut data, &mut NoProbe);
            for w in data.windows(2) {
                assert!(
                    w[0].0 < w[1].0 || (w[0].0 == w[1].0 && w[0].1 < w[1].1),
                    "{} is not stable",
                    algo.name()
                );
            }
        }
    }

    #[test]
    fn insertion_on_sorted_input_needs_n_minus_1_comparisons() {
        let mut d: Vec<u32> = (0..1000).collect();
        let mut p = CountProbe::default();
        Algo::Insertion.sort(&mut d, &mut p);
        assert_eq!(p.comparisons, 999);
    }

    #[test]
    fn merge_and_heap_stay_near_n_log_n_on_random_data() {
        let n = 4096usize;
        let bound = (n as f64 * (n as f64).log2()) as u64;
        for algo in [Algo::Merge, Algo::Heap, Algo::Quick] {
            let mut d = lcg(5, n, u32::MAX);
            let mut p = CountProbe::default();
            algo.sort(&mut d, &mut p);
            assert!(
                p.comparisons <= bound * 2,
                "{}: {} comparisons",
                algo.name(),
                p.comparisons
            );
            assert!(p.comparisons > bound / 2, "{}", algo.name());
        }
    }

    #[test]
    fn std_wrappers_do_not_count_moves() {
        assert!(!Algo::StdUnstable.counts_moves());
        assert!(!Algo::StdStable.counts_moves());
        assert!(Algo::Merge.counts_moves());
    }

    #[test]
    fn algo_names_match_serde() {
        for algo in Algo::ALL {
            let json = serde_json::to_string(&algo).unwrap();
            assert_eq!(json, format!("\"{}\"", algo.name()));
        }
    }
}
