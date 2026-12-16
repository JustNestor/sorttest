//! Менеджер експериментів: одна фонова задача одночасно, прогрес, скасування,
//! збереження результатів у `runs/{id}/`.

use std::collections::HashMap;
use std::fmt;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;

use crate::bench::{run_cell, CellResult, Outcome, RunOpts};
use crate::data::DataSpec;
use crate::sort::Algo;

// ───────────────────────────── план ─────────────────────────────

#[derive(Clone, Debug, Serialize)]
pub struct Profile {
    pub label: String,
    pub spec: DataSpec,
}

#[derive(Clone, Debug, Serialize)]
pub struct ExperimentPlan {
    pub profiles: Vec<Profile>,
    pub algorithms: Vec<Algo>,
    pub opts: RunOpts,
}

// ───────────────────────────── стан ─────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Queued,
    Running,
    Done,
    Failed,
    Cancelled,
}

impl JobState {
    pub fn is_active(self) -> bool {
        matches!(self, JobState::Queued | JobState::Running)
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct CellOutput {
    pub index: usize,
    pub label: String,
    #[serde(flatten)]
    pub cell: CellResult,
}

#[derive(Clone, Debug, Serialize)]
pub struct MachineInfo {
    pub os: &'static str,
    pub arch: &'static str,
    pub logical_cpus: usize,
    pub cpu_model: Option<String>,
    /// `debug` або `release`: таймінги з debug-збірки не мають сенсу.
    pub build: &'static str,
}

impl MachineInfo {
    pub fn detect() -> Self {
        MachineInfo {
            os: std::env::consts::OS,
            arch: std::env::consts::ARCH,
            logical_cpus: std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(1),
            cpu_model: cpu_model(),
            build: if cfg!(debug_assertions) {
                "debug"
            } else {
                "release"
            },
        }
    }
}

fn cpu_model() -> Option<String> {
    let text = std::fs::read_to_string("/proc/cpuinfo").ok()?;
    let line = text.lines().find(|l| l.starts_with("model name"))?;
    line.split(':').nth(1).map(|s| s.trim().to_string())
}

#[derive(Clone, Debug, Serialize)]
pub struct ExperimentResults {
    pub id: String,
    pub state: JobState,
    pub error: Option<String>,
    pub server_version: &'static str,
    pub machine: MachineInfo,
    pub started_unix_ms: Option<u64>,
    pub finished_unix_ms: Option<u64>,
    pub plan: ExperimentPlan,
    pub cells: Vec<CellOutput>,
}

#[derive(Clone, Debug, Serialize)]
pub struct JobStatus {
    pub id: String,
    pub state: JobState,
    pub done: usize,
    pub total: usize,
    pub cancel_requested: bool,
    pub error: Option<String>,
    pub started_unix_ms: Option<u64>,
    pub finished_unix_ms: Option<u64>,
}

struct JobData {
    state: JobState,
    done: usize,
    total: usize,
    error: Option<String>,
    started_ms: Option<u64>,
    finished_ms: Option<u64>,
    cells: Vec<CellOutput>,
}

struct Job {
    id: String,
    cancel: AtomicBool,
    plan: ExperimentPlan,
    data: Mutex<JobData>,
}

// ───────────────────────────── помилки ─────────────────────────────

#[derive(Debug)]
pub enum JobError {
    NotFound,
    Busy,
    NotFinished(JobState),
}

impl fmt::Display for JobError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            JobError::NotFound => f.write_str("experiment not found"),
            JobError::Busy => {
                f.write_str("another experiment or measurement is already running")
            }
            JobError::NotFinished(s) => write!(f, "experiment is not finished (state: {s:?})"),
        }
    }
}

impl std::error::Error for JobError {}

#[derive(Debug, PartialEq, Eq)]
pub enum DeleteOutcome {
    CancelRequested,
    Removed,
}

// ───────────────────────────── менеджер ─────────────────────────────

/// Гарантує, що одночасно виконується лише одна «важка» операція
/// (експеримент або синхронний вимір), інакше заміри спотворюються.
pub struct BusyGuard(Arc<AtomicBool>);

impl Drop for BusyGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

struct Inner {
    jobs: RwLock<HashMap<String, Arc<Job>>>,
    busy: Arc<AtomicBool>,
    counter: AtomicU64,
    runs_dir: Option<PathBuf>,
    machine: MachineInfo,
}

#[derive(Clone)]
pub struct JobManager {
    inner: Arc<Inner>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

impl JobManager {
    /// `runs_dir = None` вимикає запис на диск (для тестів).
    pub fn new(runs_dir: Option<PathBuf>) -> Self {
        JobManager {
            inner: Arc::new(Inner {
                jobs: RwLock::new(HashMap::new()),
                busy: Arc::new(AtomicBool::new(false)),
                counter: AtomicU64::new(0),
                runs_dir,
                machine: MachineInfo::detect(),
            }),
        }
    }

    pub fn try_acquire(&self) -> Option<BusyGuard> {
        self.inner
            .busy
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .ok()
            .map(|_| BusyGuard(self.inner.busy.clone()))
    }

    pub fn is_busy(&self) -> bool {
        self.inner.busy.load(Ordering::SeqCst)
    }

    fn get(&self, id: &str) -> Result<Arc<Job>, JobError> {
        self.inner
            .jobs
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .cloned()
            .ok_or(JobError::NotFound)
    }

    /// Запускає експеримент у фоні. Повертає `(id, total)`.
    /// Має викликатися з контексту tokio-runtime.
    pub fn start(&self, plan: ExperimentPlan) -> Result<(String, usize), JobError> {
        let guard = self.try_acquire().ok_or(JobError::Busy)?;
        let seq = self.inner.counter.fetch_add(1, Ordering::SeqCst) + 1;
        let id = format!("{:x}-{seq}", now_ms());
        let total = plan.profiles.len();

        let job = Arc::new(Job {
            id: id.clone(),
            cancel: AtomicBool::new(false),
            plan,
            data: Mutex::new(JobData {
                state: JobState::Queued,
                done: 0,
                total,
                error: None,
                started_ms: None,
                finished_ms: None,
                cells: Vec::new(),
            }),
        });
        self.inner
            .jobs
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id.clone(), job.clone());

        let inner = self.inner.clone();
        tokio::task::spawn_blocking(move || run_job(&inner, &job, guard));
        Ok((id, total))
    }

    pub fn status(&self, id: &str) -> Result<JobStatus, JobError> {
        let job = self.get(id)?;
        let d = lock(&job.data);
        Ok(JobStatus {
            id: job.id.clone(),
            state: d.state,
            done: d.done,
            total: d.total,
            cancel_requested: job.cancel.load(Ordering::SeqCst),
            error: d.error.clone(),
            started_unix_ms: d.started_ms,
            finished_unix_ms: d.finished_ms,
        })
    }

    pub fn results(&self, id: &str) -> Result<ExperimentResults, JobError> {
        let job = self.get(id)?;
        let state = lock(&job.data).state;
        if state.is_active() {
            return Err(JobError::NotFinished(state));
        }
        Ok(snapshot(&self.inner, &job))
    }

    /// Активну задачу скасовує, завершену — видаляє з пам'яті (файли на диску лишаються).
    pub fn delete(&self, id: &str) -> Result<DeleteOutcome, JobError> {
        let job = self.get(id)?;
        let active = lock(&job.data).state.is_active();
        if active {
            job.cancel.store(true, Ordering::SeqCst);
            Ok(DeleteOutcome::CancelRequested)
        } else {
            self.inner
                .jobs
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .remove(id);
            Ok(DeleteOutcome::Removed)
        }
    }
}

fn snapshot(inner: &Inner, job: &Job) -> ExperimentResults {
    let d = lock(&job.data);
    ExperimentResults {
        id: job.id.clone(),
        state: d.state,
        error: d.error.clone(),
        server_version: env!("CARGO_PKG_VERSION"),
        machine: inner.machine.clone(),
        started_unix_ms: d.started_ms,
        finished_unix_ms: d.finished_ms,
        plan: job.plan.clone(),
        cells: d.cells.clone(),
    }
}

fn run_job(inner: &Inner, job: &Job, _guard: BusyGuard) {
    {
        let mut d = lock(&job.data);
        d.state = JobState::Running;
        d.started_ms = Some(now_ms());
    }
    tracing::info!(id = %job.id, cells = job.plan.profiles.len(), "experiment started");

    let mut failed: Option<String> = None;
    let mut cancelled = false;

    for (index, profile) in job.plan.profiles.iter().enumerate() {
        if job.cancel.load(Ordering::SeqCst) {
            cancelled = true;
            break;
        }
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            run_cell(&profile.spec, &job.plan.algorithms, &job.plan.opts)
        }));
        match outcome {
            Ok(cell) => {
                let mut d = lock(&job.data);
                d.cells.push(CellOutput {
                    index,
                    label: profile.label.clone(),
                    cell,
                });
                d.done += 1;
            }
            Err(_) => {
                failed = Some(format!(
                    "panic while measuring profile {index} ('{}')",
                    profile.label
                ));
                break;
            }
        }
    }

    {
        let (state, error) = match (failed, cancelled) {
            (Some(e), _) => (JobState::Failed, Some(e)),
            (None, true) => (JobState::Cancelled, None),
            (None, false) => (JobState::Done, None),
        };
        let mut d = lock(&job.data);
        d.state = state;
        d.error = error;
        d.finished_ms = Some(now_ms());
    }

    if let Some(dir) = &inner.runs_dir {
        persist(dir, &snapshot(inner, job));
    }
    tracing::info!(id = %job.id, "experiment finished");
}

fn persist(dir: &Path, results: &ExperimentResults) {
    let run_dir = dir.join(&results.id);
    if let Err(e) = std::fs::create_dir_all(&run_dir) {
        tracing::warn!("cannot create {}: {e}", run_dir.display());
        return;
    }
    let files: [(&str, Result<Vec<u8>, String>); 3] = [
        (
            "plan.json",
            serde_json::to_vec_pretty(&results.plan).map_err(|e| e.to_string()),
        ),
        (
            "results.json",
            serde_json::to_vec_pretty(results).map_err(|e| e.to_string()),
        ),
        ("results.csv", Ok(to_csv(results).into_bytes())),
    ];
    for (name, content) in files {
        match content {
            Ok(bytes) => {
                if let Err(e) = std::fs::write(run_dir.join(name), bytes) {
                    tracing::warn!("cannot write {name}: {e}");
                }
            }
            Err(e) => tracing::warn!("cannot serialize {name}: {e}"),
        }
    }
}

// ───────────────────────────── CSV ─────────────────────────────

fn csv_field(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') || s.contains('\r') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

fn opt<T: ToString>(v: Option<T>) -> String {
    v.map(|x| x.to_string()).unwrap_or_default()
}

pub const CSV_HEADER: &str = "cell,label,elem,n,seed,cardinality,perturbation_ratio,segments,\
distinct_ratio,runs,sorted_pair_ratio,inversion_ratio,algorithm,skipped,median_ns,ci_low_ns,\
ci_high_ns,iqr_ns,ns_per_elem,comparisons,comparisons_norm,moves,speedup,speedup_ci_low,\
speedup_ci_high,verdict";

/// Один рядок на пару (клітинка, алгоритм).
pub fn to_csv(r: &ExperimentResults) -> String {
    let mut s = String::from(CSV_HEADER);
    s.push('\n');
    for c in &r.cells {
        let spec = &c.cell.spec;
        let f = &c.cell.features;
        for a in &c.cell.results {
            let verdict = c
                .cell
                .verdict
                .as_ref()
                .filter(|v| v.algorithms.contains(&a.algorithm))
                .map(|v| match v.outcome {
                    Outcome::Winner => "winner",
                    Outcome::Tie => "tie",
                })
                .unwrap_or("");
            let t = a.time_ns.as_ref();
            let fields: Vec<String> = vec![
                c.index.to_string(),
                csv_field(&c.label),
                spec.elem.name().to_string(),
                spec.n.to_string(),
                spec.seed.to_string(),
                opt(spec.cardinality),
                spec.perturbation_ratio.to_string(),
                csv_field(&spec.segments_label()),
                f.distinct_ratio.to_string(),
                f.runs.to_string(),
                f.sorted_pair_ratio.to_string(),
                f.inversion_ratio.to_string(),
                a.algorithm.name().to_string(),
                csv_field(a.skipped.as_deref().unwrap_or("")),
                opt(t.map(|t| t.median)),
                opt(t.map(|t| t.ci_low)),
                opt(t.map(|t| t.ci_high)),
                opt(t.map(|t| t.iqr)),
                opt(a.ns_per_elem),
                opt(a.comparisons),
                opt(a.comparisons_norm),
                opt(a.moves),
                opt(a.speedup),
                opt(a.speedup_ci.map(|x| x.0)),
                opt(a.speedup_ci.map(|x| x.1)),
                verdict.to_string(),
            ];
            s.push_str(&fields.join(","));
            s.push('\n');
        }
    }
    s
}

// ───────────────────────────── тести ─────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{default_segments, ElemType};
    use std::time::Duration;

    fn plan(cells: usize, n: usize) -> ExperimentPlan {
        ExperimentPlan {
            profiles: (0..cells)
                .map(|i| Profile {
                    label: format!("p{i}, \"quoted\""),
                    spec: DataSpec {
                        elem: ElemType::U32,
                        n,
                        segments: default_segments(),
                        cardinality: None,
                        perturbation_ratio: 0.01,
                        seed: i as u64,
                    },
                })
                .collect(),
            algorithms: vec![Algo::Merge, Algo::StdUnstable],
            opts: RunOpts::new(Some(2), Some(0), None).unwrap(),
        }
    }

    #[test]
    fn csv_escaping() {
        assert_eq!(csv_field("plain"), "plain");
        assert_eq!(csv_field("a,b"), "\"a,b\"");
        assert_eq!(csv_field("say \"hi\""), "\"say \"\"hi\"\"\"");
    }

    #[tokio::test]
    async fn experiment_runs_to_completion() {
        let jobs = JobManager::new(None);
        let (id, total) = jobs.start(plan(2, 300)).unwrap();
        assert_eq!(total, 2);

        // поки задача активна, нова не стартує
        if jobs.is_busy() {
            assert!(matches!(jobs.start(plan(1, 100)), Err(JobError::Busy)));
        }

        for _ in 0..600 {
            if !jobs.status(&id).unwrap().state.is_active() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let status = jobs.status(&id).unwrap();
        assert_eq!(status.state, JobState::Done);
        assert_eq!(status.done, 2);

        let results = jobs.results(&id).unwrap();
        assert_eq!(results.cells.len(), 2);
        let csv = to_csv(&results);
        assert_eq!(csv.lines().count(), 1 + 2 * 2);
        assert!(csv.starts_with("cell,label,"));

        // після завершення можна запускати наступну, а delete прибирає задачу
        assert!(!jobs.is_busy());
        assert_eq!(jobs.delete(&id).unwrap(), DeleteOutcome::Removed);
        assert!(matches!(jobs.status(&id), Err(JobError::NotFound)));
    }

    #[test]
    fn unknown_job_is_not_found() {
        let jobs = JobManager::new(None);
        assert!(matches!(jobs.status("nope"), Err(JobError::NotFound)));
        assert!(matches!(jobs.results("nope"), Err(JobError::NotFound)));
        assert!(matches!(jobs.delete("nope"), Err(JobError::NotFound)));
    }

    #[test]
    fn busy_guard_is_exclusive_and_released_on_drop() {
        let jobs = JobManager::new(None);
        let g = jobs.try_acquire().unwrap();
        assert!(jobs.try_acquire().is_none());
        drop(g);
        assert!(jobs.try_acquire().is_some());
    }
}
