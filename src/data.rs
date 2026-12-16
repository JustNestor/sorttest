//! Типи елементів, специфікація даних, генератор і ознаки даних.

use std::fmt;
use std::mem::size_of;

use rand::seq::SliceRandom;
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;
use serde::de::Error as _;
use serde::ser::SerializeStruct;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Максимальна кількість елементів в одному наборі.
pub const MAX_N: usize = 20_000_000;
/// Максимальний розмір одного набору в пам'яті (байти).
pub const MAX_BYTES: usize = 512 * 1024 * 1024;

// ───────────────────────────── типи елементів ─────────────────────────────

/// Елемент, який сортується за `u32`-ключем.
pub trait Keyed: Copy + Send + Sync + 'static {
    /// Розмір елемента у бінарному форматі (little-endian).
    const WIRE_SIZE: usize;
    fn key(&self) -> u32;
    /// Будує елемент з ключа і допоміжного числа (з нього виводиться payload).
    fn make(key: u32, aux: u64) -> Self;
    fn write_le(&self, out: &mut Vec<u8>);
    fn read_le(buf: &[u8]) -> Self;
}

impl Keyed for u32 {
    const WIRE_SIZE: usize = 4;
    #[inline(always)]
    fn key(&self) -> u32 {
        *self
    }
    fn make(key: u32, _aux: u64) -> Self {
        key
    }
    fn write_le(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.to_le_bytes());
    }
    fn read_le(buf: &[u8]) -> Self {
        u32::from_le_bytes(buf[0..4].try_into().unwrap())
    }
}

impl Keyed for (u32, u64) {
    const WIRE_SIZE: usize = 12;
    #[inline(always)]
    fn key(&self) -> u32 {
        self.0
    }
    fn make(key: u32, aux: u64) -> Self {
        (key, aux)
    }
    fn write_le(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.0.to_le_bytes());
        out.extend_from_slice(&self.1.to_le_bytes());
    }
    fn read_le(buf: &[u8]) -> Self {
        (
            u32::from_le_bytes(buf[0..4].try_into().unwrap()),
            u64::from_le_bytes(buf[4..12].try_into().unwrap()),
        )
    }
}

/// «Важкий» запис: ключ (4 байти) + payload (124 байти) = 128 байт.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct Record128 {
    pub key: u32,
    pub payload: [u8; 124],
}

impl Keyed for Record128 {
    const WIRE_SIZE: usize = 128;
    #[inline(always)]
    fn key(&self) -> u32 {
        self.key
    }
    fn make(key: u32, aux: u64) -> Self {
        // payload детерміновано виводиться з aux (splitmix64)
        let mut payload = [0u8; 124];
        let mut s = aux ^ 0x9E37_79B9_7F4A_7C15;
        for chunk in payload.chunks_mut(8) {
            s = s.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = s;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^= z >> 31;
            let bytes = z.to_le_bytes();
            chunk.copy_from_slice(&bytes[..chunk.len()]);
        }
        Record128 { key, payload }
    }
    fn write_le(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.key.to_le_bytes());
        out.extend_from_slice(&self.payload);
    }
    fn read_le(buf: &[u8]) -> Self {
        let mut payload = [0u8; 124];
        payload.copy_from_slice(&buf[4..128]);
        Record128 {
            key: u32::from_le_bytes(buf[0..4].try_into().unwrap()),
            payload,
        }
    }
}

// serde не вміє масиви довші за 32 елементи, тому реалізуємо вручну.
impl Serialize for Record128 {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut st = s.serialize_struct("Record128", 2)?;
        st.serialize_field("key", &self.key)?;
        st.serialize_field("payload", &self.payload[..])?;
        st.end()
    }
}

impl<'de> Deserialize<'de> for Record128 {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Raw {
            key: u32,
            payload: Vec<u8>,
        }
        let raw = Raw::deserialize(d)?;
        let payload: [u8; 124] = raw
            .payload
            .try_into()
            .map_err(|_| D::Error::custom("payload must contain exactly 124 bytes"))?;
        Ok(Record128 {
            key: raw.key,
            payload,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ElemType {
    U32,
    Pair,
    Record128,
}

impl ElemType {
    pub fn name(self) -> &'static str {
        match self {
            ElemType::U32 => "u32",
            ElemType::Pair => "pair",
            ElemType::Record128 => "record128",
        }
    }
    pub fn code(self) -> u8 {
        match self {
            ElemType::U32 => 0,
            ElemType::Pair => 1,
            ElemType::Record128 => 2,
        }
    }
    pub fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(ElemType::U32),
            1 => Some(ElemType::Pair),
            2 => Some(ElemType::Record128),
            _ => None,
        }
    }
    /// Розмір елемента в пам'яті.
    pub fn mem_size(self) -> usize {
        match self {
            ElemType::U32 => size_of::<u32>(),
            ElemType::Pair => size_of::<(u32, u64)>(),
            ElemType::Record128 => size_of::<Record128>(),
        }
    }
    /// Розмір елемента у бінарному форматі.
    pub fn wire_size(self) -> usize {
        match self {
            ElemType::U32 => <u32 as Keyed>::WIRE_SIZE,
            ElemType::Pair => <(u32, u64) as Keyed>::WIRE_SIZE,
            ElemType::Record128 => <Record128 as Keyed>::WIRE_SIZE,
        }
    }
}

// ───────────────────────────── специфікація ─────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pattern {
    /// Випадковий порядок.
    Random,
    /// Відсортовано за зростанням (за `run_length` — окремими серіями).
    Sorted,
    /// Відсортовано за спаданням (за `run_length` — окремими серіями).
    Reversed,
    /// Відсортовано, потім `round(perturbation_ratio · len)` випадкових обмінів.
    NearlySorted,
}

impl Pattern {
    pub fn name(self) -> &'static str {
        match self {
            Pattern::Random => "random",
            Pattern::Sorted => "sorted",
            Pattern::Reversed => "reversed",
            Pattern::NearlySorted => "nearly_sorted",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Segment {
    pub pattern: Pattern,
    /// Частка масиву, яку займає сегмент, у (0, 1].
    pub fraction: f64,
    /// Довжина серій для `Sorted`/`Reversed`; `None` — один відрізок на весь сегмент.
    pub run_length: Option<usize>,
}

pub fn default_segments() -> Vec<Segment> {
    vec![Segment {
        pattern: Pattern::Random,
        fraction: 1.0,
        run_length: None,
    }]
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DataSpec {
    pub elem: ElemType,
    pub n: usize,
    pub segments: Vec<Segment>,
    /// Розмір діапазону значень ключа `[0, k)`. `None` — ключі попарно різні (перестановка `0..n`).
    pub cardinality: Option<u32>,
    pub perturbation_ratio: f64,
    pub seed: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SpecError {
    /// Специфікація некоректна (400).
    Invalid(String),
    /// Коректна, але нереалізовна (422).
    Unrealizable(String),
}

impl fmt::Display for SpecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SpecError::Invalid(m) | SpecError::Unrealizable(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for SpecError {}

impl DataSpec {
    pub fn validate(&self) -> Result<(), SpecError> {
        if self.n < 2 {
            return Err(SpecError::Invalid("n must be at least 2".into()));
        }
        if self.n > MAX_N {
            return Err(SpecError::Unrealizable(format!(
                "n = {} exceeds the limit {MAX_N}",
                self.n
            )));
        }
        if self.n * self.elem.mem_size() > MAX_BYTES {
            return Err(SpecError::Unrealizable(format!(
                "dataset of {} x {} bytes exceeds the limit of {MAX_BYTES} bytes",
                self.n,
                self.elem.mem_size()
            )));
        }
        if !(0.0..=1.0).contains(&self.perturbation_ratio) {
            return Err(SpecError::Invalid(
                "perturbation_ratio must be in [0, 1]".into(),
            ));
        }
        if self.segments.is_empty() {
            return Err(SpecError::Invalid(
                "at least one segment is required".into(),
            ));
        }
        let mut sum = 0.0;
        for (i, s) in self.segments.iter().enumerate() {
            if !(s.fraction > 0.0 && s.fraction <= 1.0) {
                return Err(SpecError::Invalid(format!(
                    "segment {i}: fraction must be in (0, 1]"
                )));
            }
            if s.run_length == Some(0) {
                return Err(SpecError::Invalid(format!(
                    "segment {i}: run_length must be at least 1"
                )));
            }
            sum += s.fraction;
        }
        if (sum - 1.0).abs() > 1e-6 {
            return Err(SpecError::Invalid(format!(
                "segment fractions sum to {sum}, expected 1.0"
            )));
        }
        if let Some(k) = self.cardinality {
            if k == 0 {
                return Err(SpecError::Invalid("cardinality must be at least 1".into()));
            }
            if k as usize > self.n {
                return Err(SpecError::Unrealizable(format!(
                    "cardinality {k} exceeds n = {}",
                    self.n
                )));
            }
        }
        Ok(())
    }

    /// Компактний опис сегментів, напр. `sorted:0.500:run16|random:0.500`.
    pub fn segments_label(&self) -> String {
        self.segments
            .iter()
            .map(|s| match s.run_length {
                Some(r) => format!("{}:{:.3}:run{r}", s.pattern.name(), s.fraction),
                None => format!("{}:{:.3}", s.pattern.name(), s.fraction),
            })
            .collect::<Vec<_>>()
            .join("|")
    }
}

// ───────────────────────────── генератор ─────────────────────────────

/// Генерує ключі за специфікацією (специфікація має бути провалідована).
/// Ключі однакові для всіх типів елементів при однаковому seed.
pub fn generate_keys(spec: &DataSpec) -> Vec<u32> {
    let mut rng = ChaCha8Rng::seed_from_u64(spec.seed);
    let n = spec.n;

    let mut keys: Vec<u32> = match spec.cardinality {
        None => {
            let mut v: Vec<u32> = (0..n as u32).collect();
            v.shuffle(&mut rng);
            v
        }
        Some(k) => (0..n).map(|_| rng.gen_range(0..k)).collect(),
    };

    let last = spec.segments.len().saturating_sub(1);
    let mut start = 0usize;
    let mut acc = 0.0f64;
    for (i, seg) in spec.segments.iter().enumerate() {
        let end = if i == last {
            n
        } else {
            acc += seg.fraction;
            ((acc * n as f64).round() as usize).clamp(start, n)
        };
        apply_pattern(
            &mut keys[start..end],
            seg,
            spec.perturbation_ratio,
            &mut rng,
        );
        start = end;
    }
    keys
}

fn apply_pattern(s: &mut [u32], seg: &Segment, ratio: f64, rng: &mut ChaCha8Rng) {
    match seg.pattern {
        Pattern::Random => {}
        Pattern::Sorted => sort_runs(s, seg.run_length, false),
        Pattern::Reversed => sort_runs(s, seg.run_length, true),
        Pattern::NearlySorted => {
            s.sort_unstable();
            if s.len() >= 2 {
                let swaps = (ratio * s.len() as f64).round() as usize;
                for _ in 0..swaps {
                    let a = rng.gen_range(0..s.len());
                    let b = rng.gen_range(0..s.len());
                    s.swap(a, b);
                }
            }
        }
    }
}

fn sort_runs(s: &mut [u32], run_length: Option<usize>, descending: bool) {
    let len = run_length.unwrap_or(s.len()).max(1);
    for chunk in s.chunks_mut(len) {
        if descending {
            chunk.sort_unstable_by(|a, b| b.cmp(a));
        } else {
            chunk.sort_unstable();
        }
    }
}

pub fn generate<T: Keyed>(spec: &DataSpec) -> Vec<T> {
    let keys = generate_keys(spec);
    // окремий потік для payload, щоб ключі не залежали від типу елемента
    let mut rng = ChaCha8Rng::seed_from_u64(spec.seed ^ 0xA5A5_A5A5_5A5A_5A5A);
    keys.into_iter()
        .map(|k| T::make(k, rng.gen::<u64>()))
        .collect()
}

// ───────────────────────────── набір будь-якого типу ─────────────────────────────

#[derive(Clone)]
pub enum AnyData {
    U32(Vec<u32>),
    Pair(Vec<(u32, u64)>),
    Record(Vec<Record128>),
}

impl AnyData {
    pub fn generate(spec: &DataSpec) -> Self {
        match spec.elem {
            ElemType::U32 => AnyData::U32(generate(spec)),
            ElemType::Pair => AnyData::Pair(generate(spec)),
            ElemType::Record128 => AnyData::Record(generate(spec)),
        }
    }

    pub fn elem(&self) -> ElemType {
        match self {
            AnyData::U32(_) => ElemType::U32,
            AnyData::Pair(_) => ElemType::Pair,
            AnyData::Record(_) => ElemType::Record128,
        }
    }

    pub fn len(&self) -> usize {
        match self {
            AnyData::U32(v) => v.len(),
            AnyData::Pair(v) => v.len(),
            AnyData::Record(v) => v.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn keys(&self) -> Vec<u32> {
        match self {
            AnyData::U32(v) => v.clone(),
            AnyData::Pair(v) => v.iter().map(|x| x.key()).collect(),
            AnyData::Record(v) => v.iter().map(|x| x.key()).collect(),
        }
    }

    pub fn features(&self) -> DataFeatures {
        features_of_keys(&self.keys())
    }

    /// Наївне JSON-подання (для порівняння з бінарним форматом).
    pub fn to_json(&self) -> Vec<u8> {
        match self {
            AnyData::U32(v) => serde_json::to_vec(v),
            AnyData::Pair(v) => serde_json::to_vec(v),
            AnyData::Record(v) => serde_json::to_vec(v),
        }
        .expect("serialization of plain data cannot fail")
    }

    pub fn from_json(elem: ElemType, bytes: &[u8]) -> Result<Self, serde_json::Error> {
        match elem {
            ElemType::U32 => serde_json::from_slice::<Vec<u32>>(bytes).map(AnyData::U32),
            ElemType::Pair => serde_json::from_slice::<Vec<(u32, u64)>>(bytes).map(AnyData::Pair),
            ElemType::Record128 => {
                serde_json::from_slice::<Vec<Record128>>(bytes).map(AnyData::Record)
            }
        }
    }
}

// ───────────────────────────── ознаки даних ─────────────────────────────

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DataFeatures {
    pub n: usize,
    pub distinct: usize,
    pub distinct_ratio: f64,
    /// Кількість максимальних неспадних серій (natural runs).
    pub runs: usize,
    /// Частка сусідніх пар `a[i] <= a[i+1]`.
    pub sorted_pair_ratio: f64,
    /// Кількість строгих інверсій `i < j, a[i] > a[j]`.
    pub inversions: u64,
    /// `inversions / (n(n-1)/2)`.
    pub inversion_ratio: f64,
}

pub fn features_of_keys(keys: &[u32]) -> DataFeatures {
    let n = keys.len();
    if n == 0 {
        return DataFeatures {
            n: 0,
            distinct: 0,
            distinct_ratio: 0.0,
            runs: 0,
            sorted_pair_ratio: 1.0,
            inversions: 0,
            inversion_ratio: 0.0,
        };
    }

    let mut uniq = keys.to_vec();
    uniq.sort_unstable();
    uniq.dedup();
    let distinct = uniq.len();
    drop(uniq);

    let mut runs = 1usize;
    let mut ordered = 0usize;
    for w in keys.windows(2) {
        if w[0] <= w[1] {
            ordered += 1;
        } else {
            runs += 1;
        }
    }
    let pairs = n - 1;
    let sorted_pair_ratio = if pairs == 0 {
        1.0
    } else {
        ordered as f64 / pairs as f64
    };

    let inversions = count_inversions(keys);
    let total_pairs = n as f64 * (n as f64 - 1.0) / 2.0;
    let inversion_ratio = if total_pairs > 0.0 {
        inversions as f64 / total_pairs
    } else {
        0.0
    };

    DataFeatures {
        n,
        distinct,
        distinct_ratio: distinct as f64 / n as f64,
        runs,
        sorted_pair_ratio,
        inversions,
        inversion_ratio,
    }
}

/// Кількість строгих інверсій за O(n log n) (злиття).
pub fn count_inversions(keys: &[u32]) -> u64 {
    let mut v = keys.to_vec();
    let mut buf = v.clone();
    inv_rec(&mut v, &mut buf)
}

fn inv_rec(v: &mut [u32], buf: &mut [u32]) -> u64 {
    let n = v.len();
    if n < 2 {
        return 0;
    }
    let mid = n / 2;
    let mut count = {
        let (l, r) = v.split_at_mut(mid);
        let (bl, br) = buf.split_at_mut(mid);
        inv_rec(l, bl) + inv_rec(r, br)
    };
    let (mut i, mut j, mut k) = (0usize, mid, 0usize);
    while i < mid && j < n {
        if v[i] <= v[j] {
            buf[k] = v[i];
            i += 1;
        } else {
            buf[k] = v[j];
            j += 1;
            count += (mid - i) as u64;
        }
        k += 1;
    }
    while i < mid {
        buf[k] = v[i];
        i += 1;
        k += 1;
    }
    while j < n {
        buf[k] = v[j];
        j += 1;
        k += 1;
    }
    v.copy_from_slice(&buf[..n]);
    count
}

// ───────────────────────────── тести ─────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(n: usize, segments: Vec<Segment>, cardinality: Option<u32>) -> DataSpec {
        DataSpec {
            elem: ElemType::U32,
            n,
            segments,
            cardinality,
            perturbation_ratio: 0.05,
            seed: 123,
        }
    }

    fn seg(pattern: Pattern, fraction: f64, run_length: Option<usize>) -> Segment {
        Segment {
            pattern,
            fraction,
            run_length,
        }
    }

    #[test]
    fn element_sizes() {
        assert_eq!(size_of::<Record128>(), 128);
        assert_eq!(ElemType::Record128.wire_size(), 128);
        assert_eq!(ElemType::U32.wire_size(), 4);
        assert_eq!(ElemType::Pair.wire_size(), 12);
    }

    #[test]
    fn same_seed_same_data() {
        let s = spec(1000, default_segments(), Some(10));
        assert_eq!(generate_keys(&s), generate_keys(&s));
        let a: Vec<(u32, u64)> = generate(&s);
        let b: Vec<(u32, u64)> = generate(&s);
        assert_eq!(a, b);
    }

    #[test]
    fn keys_do_not_depend_on_element_type() {
        let s = spec(500, default_segments(), None);
        let u: Vec<u32> = generate(&s);
        let p: Vec<(u32, u64)> = generate(&s);
        let r: Vec<Record128> = generate(&s);
        assert_eq!(u, p.iter().map(|x| x.0).collect::<Vec<_>>());
        assert_eq!(u, r.iter().map(|x| x.key).collect::<Vec<_>>());
    }

    #[test]
    fn cardinality_bounds_values() {
        let s = spec(2000, default_segments(), Some(10));
        let keys = generate_keys(&s);
        assert!(keys.iter().all(|&k| k < 10));
        assert!(features_of_keys(&keys).distinct <= 10);
    }

    #[test]
    fn no_cardinality_gives_distinct_keys() {
        let s = spec(1000, default_segments(), None);
        assert_eq!(features_of_keys(&generate_keys(&s)).distinct, 1000);
    }

    #[test]
    fn segments_apply_in_order() {
        let s = spec(
            100,
            vec![
                seg(Pattern::Sorted, 0.5, None),
                seg(Pattern::Reversed, 0.5, None),
            ],
            None,
        );
        let k = generate_keys(&s);
        assert!(k[..50].windows(2).all(|w| w[0] <= w[1]));
        assert!(k[50..].windows(2).all(|w| w[0] >= w[1]));
    }

    #[test]
    fn sorted_runs_have_requested_length() {
        let s = spec(160, vec![seg(Pattern::Sorted, 1.0, Some(16))], None);
        let k = generate_keys(&s);
        for chunk in k.chunks(16) {
            assert!(chunk.windows(2).all(|w| w[0] <= w[1]));
        }
        assert!(features_of_keys(&k).runs > 1);
    }

    #[test]
    fn nearly_sorted_is_mostly_ordered() {
        let s = spec(1000, vec![seg(Pattern::NearlySorted, 1.0, None)], None);
        let f = features_of_keys(&generate_keys(&s));
        assert!(f.inversions > 0);
        assert!(f.inversion_ratio < 0.3, "ratio = {}", f.inversion_ratio);
    }

    #[test]
    fn features_on_known_arrays() {
        let f = features_of_keys(&[3, 1, 2]);
        assert_eq!(f.inversions, 2);
        assert_eq!(f.runs, 2);
        assert_eq!(f.distinct, 3);
        assert!((f.sorted_pair_ratio - 0.5).abs() < 1e-12);

        assert_eq!(count_inversions(&[1, 2, 3, 4]), 0);
        assert_eq!(count_inversions(&[3, 2, 1]), 3);
        assert_eq!(count_inversions(&[2, 2, 2]), 0);

        let rev = spec(100, vec![seg(Pattern::Reversed, 1.0, None)], None);
        let f = features_of_keys(&generate_keys(&rev));
        assert_eq!(f.inversions, 100 * 99 / 2);
    }

    #[test]
    fn validation_rules() {
        let ok = spec(10, default_segments(), None);
        assert!(ok.validate().is_ok());

        let tiny = spec(1, default_segments(), None);
        assert!(matches!(tiny.validate(), Err(SpecError::Invalid(_))));

        let bad_sum = spec(10, vec![seg(Pattern::Random, 0.5, None)], None);
        assert!(matches!(bad_sum.validate(), Err(SpecError::Invalid(_))));

        let big_card = spec(10, default_segments(), Some(11));
        assert!(matches!(
            big_card.validate(),
            Err(SpecError::Unrealizable(_))
        ));

        let huge = spec(MAX_N + 1, default_segments(), None);
        assert!(matches!(huge.validate(), Err(SpecError::Unrealizable(_))));
    }

    #[test]
    fn json_round_trip_for_all_types() {
        for elem in [ElemType::U32, ElemType::Pair, ElemType::Record128] {
            let mut s = spec(50, default_segments(), None);
            s.elem = elem;
            let data = AnyData::generate(&s);
            let json = data.to_json();
            let back = AnyData::from_json(elem, &json).unwrap();
            assert_eq!(back.keys(), data.keys());
        }
    }
}
