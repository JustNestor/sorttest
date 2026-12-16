//! HTTP-шар: хендлери, DTO, помилки, бінарний формат.

use std::fmt;
use std::hint::black_box;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{DefaultBodyLimit, Path, RawQuery, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tower_http::cors::CorsLayer;
use tower_http::trace::TraceLayer;

use crate::bench::{self, AlgoResult, RunOpts};
use crate::data::{
    default_segments, AnyData, DataFeatures, DataSpec, ElemType, Pattern, Segment, SpecError,
    Keyed, Record128, MAX_N,
};
use crate::jobs::{
    to_csv, BusyGuard, DeleteOutcome, ExperimentPlan, JobError, JobManager, Profile,
};
use crate::sort::Algo;

/// Максимальний розмір тіла запиту.
pub const MAX_BODY: usize = 64 * 1024 * 1024;
/// Максимум профілів в одному експерименті.
pub const MAX_PROFILES: usize = 2000;
/// Максимум елементів, які `/api/sort` повертає в JSON (`return_keys`).
pub const MAX_RETURN_KEYS: usize = 1_000_000;
/// Обмеження розміру набору для `/api/transport/bench` (байти в пам'яті).
pub const TRANSPORT_MAX_BYTES: usize = 32 * 1024 * 1024;
const TRANSPORT_MAX_REPEATS: usize = 50;

#[derive(Clone)]
pub struct AppState {
    pub jobs: JobManager,
}

// ───────────────────────────── помилки ─────────────────────────────

#[derive(Debug)]
pub enum ApiError {
    BadRequest(String),
    NotFound(String),
    Conflict(String),
    PayloadTooLarge(String),
    UnsupportedMediaType(String),
    Unprocessable(String),
    Internal(String),
}

#[derive(Serialize)]
struct ErrorBody {
    code: &'static str,
    message: String,
    request_id: String,
}

static REQUEST_COUNTER: AtomicU64 = AtomicU64::new(0);

fn next_request_id() -> String {
    format!("req-{:06x}", REQUEST_COUNTER.fetch_add(1, Ordering::Relaxed) + 1)
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ApiError::BadRequest(m)
            | ApiError::NotFound(m)
            | ApiError::Conflict(m)
            | ApiError::PayloadTooLarge(m)
            | ApiError::UnsupportedMediaType(m)
            | ApiError::Unprocessable(m)
            | ApiError::Internal(m) => f.write_str(m),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let request_id = next_request_id();
        let (status, code) = match &self {
            ApiError::BadRequest(_) => (StatusCode::BAD_REQUEST, "bad_request"),
            ApiError::NotFound(_) => (StatusCode::NOT_FOUND, "not_found"),
            ApiError::Conflict(_) => (StatusCode::CONFLICT, "conflict"),
            ApiError::PayloadTooLarge(_) => (StatusCode::PAYLOAD_TOO_LARGE, "payload_too_large"),
            ApiError::UnsupportedMediaType(_) => {
                (StatusCode::UNSUPPORTED_MEDIA_TYPE, "unsupported_media_type")
            }
            ApiError::Unprocessable(_) => (StatusCode::UNPROCESSABLE_ENTITY, "unprocessable"),
            ApiError::Internal(_) => (StatusCode::INTERNAL_SERVER_ERROR, "internal"),
        };
        let message = self.to_string();
        if status == StatusCode::INTERNAL_SERVER_ERROR {
            tracing::error!(%request_id, "internal error: {message}");
        }
        (
            status,
            Json(ErrorBody {
                code,
                message,
                request_id,
            }),
        )
            .into_response()
    }
}

impl From<SpecError> for ApiError {
    fn from(e: SpecError) -> Self {
        match e {
            SpecError::Invalid(m) => ApiError::BadRequest(m),
            SpecError::Unrealizable(m) => ApiError::Unprocessable(m),
        }
    }
}

impl From<JobError> for ApiError {
    fn from(e: JobError) -> Self {
        match e {
            JobError::NotFound => ApiError::NotFound(e.to_string()),
            JobError::Busy | JobError::NotFinished(_) => ApiError::Conflict(e.to_string()),
        }
    }
}

fn busy_error() -> ApiError {
    ApiError::Conflict(JobError::Busy.to_string())
}

// ───────────────────────────── DTO ─────────────────────────────

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SegmentDto {
    pub pattern: Pattern,
    pub fraction: f64,
    pub run_length: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DataSpecDto {
    pub elem: ElemType,
    pub n: i64,
    pub segments: Option<Vec<SegmentDto>>,
    pub cardinality: Option<i64>,
    pub perturbation_ratio: Option<f64>,
    pub seed: Option<u64>,
}

impl TryFrom<DataSpecDto> for DataSpec {
    type Error = SpecError;

    fn try_from(d: DataSpecDto) -> Result<Self, SpecError> {
        let n = usize::try_from(d.n)
            .map_err(|_| SpecError::Invalid("n must not be negative".into()))?;

        let segments = match d.segments {
            None => default_segments(),
            Some(list) => {
                let mut out = Vec::with_capacity(list.len());
                for (i, s) in list.into_iter().enumerate() {
                    let run_length = match s.run_length {
                        None => None,
                        Some(r) if r >= 1 => Some(r as usize),
                        Some(_) => {
                            return Err(SpecError::Invalid(format!(
                                "segment {i}: run_length must be at least 1"
                            )))
                        }
                    };
                    out.push(Segment {
                        pattern: s.pattern,
                        fraction: s.fraction,
                        run_length,
                    });
                }
                out
            }
        };

        let cardinality = match d.cardinality {
            None => None,
            Some(k) if k >= 1 && k <= u32::MAX as i64 => Some(k as u32),
            Some(_) => {
                return Err(SpecError::Invalid(
                    "cardinality must be in 1..=4294967295".into(),
                ))
            }
        };

        let spec = DataSpec {
            elem: d.elem,
            n,
            segments,
            cardinality,
            perturbation_ratio: d.perturbation_ratio.unwrap_or(0.01),
            seed: d.seed.unwrap_or(42),
        };
        spec.validate()?;
        Ok(spec)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SortRequestDto {
    algorithm: Algo,
    spec: Option<DataSpecDto>,
    keys: Option<Vec<u32>>,
    repeats: Option<usize>,
    warmup: Option<usize>,
    return_keys: Option<bool>,
}

#[derive(Deserialize, Default)]
struct SortQuery {
    algorithm: Option<Algo>,
    repeats: Option<usize>,
    warmup: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProfileDto {
    label: Option<String>,
    spec: DataSpecDto,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlanDto {
    profiles: Vec<ProfileDto>,
    algorithms: Option<Vec<Algo>>,
    repeats: Option<usize>,
    warmup: Option<usize>,
    baseline: Option<Algo>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TransportRequestDto {
    spec: DataSpecDto,
    repeats: Option<usize>,
    algorithm: Option<Algo>,
}

#[derive(Serialize)]
struct AlgorithmInfo {
    name: &'static str,
    stable: bool,
    extra_memory: &'static str,
    counts_moves: bool,
    max_n: Option<usize>,
}

#[derive(Serialize)]
struct FeaturesResponse {
    spec: DataSpec,
    features: DataFeatures,
}

#[derive(Serialize)]
struct SortResponse {
    algorithm: Algo,
    elem: ElemType,
    n: usize,
    features: DataFeatures,
    result: AlgoResult,
    #[serde(skip_serializing_if = "Option::is_none")]
    sorted_keys: Option<Vec<u32>>,
}

#[derive(Serialize)]
struct CreatedResponse {
    id: String,
    state: &'static str,
    total: usize,
    status_url: String,
    results_url: String,
}

#[derive(Serialize)]
struct FormatStats {
    bytes: usize,
    bytes_per_elem: f64,
    encode_ns_median: f64,
    decode_ns_median: f64,
}

#[derive(Serialize)]
struct TransportResponse {
    elem: ElemType,
    n: usize,
    repeats: usize,
    json: FormatStats,
    binary: FormatStats,
    size_ratio_json_over_binary: f64,
    sort_algorithm: Algo,
    sort_median_ns: Option<f64>,
}

// ───────────────────────────── допоміжні ─────────────────────────────

fn body_bytes(b: Result<Bytes, BytesRejection>) -> Result<Bytes, ApiError> {
    b.map_err(|e| {
        if e.into_response().status() == StatusCode::PAYLOAD_TOO_LARGE {
            ApiError::PayloadTooLarge(format!("request body exceeds {MAX_BODY} bytes"))
        } else {
            ApiError::BadRequest("could not read the request body".into())
        }
    })
}

fn parse_json<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, ApiError> {
    serde_json::from_slice(bytes).map_err(|e| ApiError::BadRequest(format!("invalid JSON: {e}")))
}

fn media_type(headers: &HeaderMap, name: header::HeaderName) -> String {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(';').next())
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default()
}

fn accepts(headers: &HeaderMap, mime: &str) -> bool {
    headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_ascii_lowercase().contains(mime))
        .unwrap_or(false)
}

/// Виконує важку роботу в blocking-пулі, утримуючи `BusyGuard` до кінця.
async fn blocking<T, F>(guard: BusyGuard, f: F) -> Result<T, ApiError>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    tokio::task::spawn_blocking(move || {
        let _guard = guard;
        f()
    })
    .await
    .map_err(|e| ApiError::Internal(format!("worker task failed: {e}")))
}

fn spec_err_at(i: usize, e: SpecError) -> ApiError {
    match e {
        SpecError::Invalid(m) => ApiError::BadRequest(format!("profiles[{i}]: {m}")),
        SpecError::Unrealizable(m) => ApiError::Unprocessable(format!("profiles[{i}]: {m}")),
    }
}

fn build_plan(dto: PlanDto) -> Result<ExperimentPlan, ApiError> {
    if dto.profiles.is_empty() {
        return Err(ApiError::BadRequest("profiles must not be empty".into()));
    }
    if dto.profiles.len() > MAX_PROFILES {
        return Err(ApiError::Unprocessable(format!(
            "at most {MAX_PROFILES} profiles per experiment"
        )));
    }
    let opts = RunOpts::new(dto.repeats, dto.warmup, dto.baseline).map_err(ApiError::BadRequest)?;

    let mut algorithms = dto.algorithms.unwrap_or_else(|| Algo::ALL.to_vec());
    let mut seen: Vec<Algo> = Vec::new();
    algorithms.retain(|a| {
        if seen.contains(a) {
            false
        } else {
            seen.push(*a);
            true
        }
    });
    if algorithms.is_empty() {
        return Err(ApiError::BadRequest("algorithms must not be empty".into()));
    }

    let mut profiles = Vec::with_capacity(dto.profiles.len());
    for (i, p) in dto.profiles.into_iter().enumerate() {
        let spec = DataSpec::try_from(p.spec).map_err(|e| spec_err_at(i, e))?;
        let label = p
            .label
            .filter(|l| !l.trim().is_empty())
            .unwrap_or_else(|| format!("profile-{i}"));
        profiles.push(Profile { label, spec });
    }
    Ok(ExperimentPlan {
        profiles,
        algorithms,
        opts,
    })
}

// ───────────────────────────── бінарний формат ─────────────────────────────
//
// Заголовок (16 байт): "SLB" | версія (1) | код типу | 3 нульові байти | n: u64 LE.
// Далі n елементів у little-endian (u32 = 4, pair = 12, record128 = 128 байт).

const FRAME_MAGIC: [u8; 3] = *b"SLB";
const FRAME_VERSION: u8 = 1;
const FRAME_HEADER: usize = 16;

fn encode_vec<T: Keyed>(v: &[T], code: u8) -> Vec<u8> {
    let mut out = Vec::with_capacity(FRAME_HEADER + v.len() * T::WIRE_SIZE);
    out.extend_from_slice(&FRAME_MAGIC);
    out.push(FRAME_VERSION);
    out.push(code);
    out.extend_from_slice(&[0u8; 3]);
    out.extend_from_slice(&(v.len() as u64).to_le_bytes());
    for x in v {
        x.write_le(&mut out);
    }
    out
}

pub fn encode_frame(data: &AnyData) -> Vec<u8> {
    match data {
        AnyData::U32(v) => encode_vec(v, ElemType::U32.code()),
        AnyData::Pair(v) => encode_vec(v, ElemType::Pair.code()),
        AnyData::Record(v) => encode_vec(v, ElemType::Record128.code()),
    }
}

fn decode_vec<T: Keyed>(payload: &[u8], n: usize) -> Vec<T> {
    payload
        .chunks_exact(T::WIRE_SIZE)
        .take(n)
        .map(T::read_le)
        .collect()
}

pub fn decode_frame(buf: &[u8]) -> Result<AnyData, ApiError> {
    if buf.len() < FRAME_HEADER {
        return Err(ApiError::BadRequest(
            "binary frame is shorter than the 16-byte header".into(),
        ));
    }
    if buf[0..3] != FRAME_MAGIC {
        return Err(ApiError::BadRequest("bad magic, expected \"SLB\"".into()));
    }
    if buf[3] != FRAME_VERSION {
        return Err(ApiError::BadRequest(format!(
            "unsupported frame version {}",
            buf[3]
        )));
    }
    let elem = ElemType::from_code(buf[4])
        .ok_or_else(|| ApiError::BadRequest(format!("unknown element type code {}", buf[4])))?;
    if buf[5..8] != [0, 0, 0] {
        return Err(ApiError::BadRequest("reserved header bytes must be 0".into()));
    }
    let n = u64::from_le_bytes(buf[8..16].try_into().unwrap());
    if n < 2 {
        return Err(ApiError::BadRequest("n must be at least 2".into()));
    }
    if n > MAX_N as u64 {
        return Err(ApiError::Unprocessable(format!(
            "n = {n} exceeds the limit {MAX_N}"
        )));
    }
    let n = n as usize;
    let expected = n
        .checked_mul(elem.wire_size())
        .and_then(|x| x.checked_add(FRAME_HEADER));
    if expected != Some(buf.len()) {
        return Err(ApiError::BadRequest(format!(
            "length mismatch: header announces {n} elements of {} bytes, body has {} bytes",
            elem.wire_size(),
            buf.len()
        )));
    }
    let payload = &buf[FRAME_HEADER..];
    Ok(match elem {
        ElemType::U32 => AnyData::U32(decode_vec(payload, n)),
        ElemType::Pair => AnyData::Pair(decode_vec(payload, n)),
        ElemType::Record128 => AnyData::Record(decode_vec::<Record128>(payload, n)),
    })
}

// ───────────────────────────── роутер ─────────────────────────────

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/api/health", get(health))
        .route("/api/algorithms", get(algorithms))
        .route("/api/data/features", post(data_features))
        .route("/api/sort", post(sort))
        .route("/api/experiments", post(create_experiment))
        .route(
            "/api/experiments/:id",
            get(experiment_status).delete(delete_experiment),
        )
        .route("/api/experiments/:id/results", get(experiment_results))
        .route("/api/experiments/:id/results.csv", get(experiment_csv))
        .route("/api/transport/bench", post(transport_bench))
        .fallback(fallback)
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .layer(TraceLayer::new_for_http())
        .layer(CorsLayer::permissive())
        .with_state(state)
}

async fn fallback() -> ApiError {
    ApiError::NotFound("route not found".into())
}

// ───────────────────────────── хендлери ─────────────────────────────

async fn health() -> Json<serde_json::Value> {
    Json(json!({ "status": "ok", "version": env!("CARGO_PKG_VERSION") }))
}

async fn algorithms() -> Json<Vec<AlgorithmInfo>> {
    Json(
        Algo::ALL
            .iter()
            .map(|a| AlgorithmInfo {
                name: a.name(),
                stable: a.stable(),
                extra_memory: a.extra_memory(),
                counts_moves: a.counts_moves(),
                max_n: a.max_n(),
            })
            .collect(),
    )
}

async fn data_features(
    State(st): State<AppState>,
    body: Result<Bytes, BytesRejection>,
) -> Result<Json<FeaturesResponse>, ApiError> {
    let body = body_bytes(body)?;
    let dto: DataSpecDto = parse_json(&body)?;
    let spec = DataSpec::try_from(dto)?;
    let guard = st.jobs.try_acquire().ok_or_else(busy_error)?;
    let features = blocking(guard, {
        let spec = spec.clone();
        move || AnyData::generate(&spec).features()
    })
    .await?;
    Ok(Json(FeaturesResponse { spec, features }))
}

enum InputData {
    Spec(DataSpec),
    Ready(AnyData),
}

struct SortJob {
    algo: Algo,
    input: InputData,
    opts: RunOpts,
    return_keys: bool,
}

struct SortOutcome {
    elem: ElemType,
    n: usize,
    features: DataFeatures,
    result: AlgoResult,
    sorted: Option<AnyData>,
}

fn compute_sort(job: SortJob) -> SortOutcome {
    let data = match job.input {
        InputData::Spec(spec) => AnyData::generate(&spec),
        InputData::Ready(d) => d,
    };
    let features = data.features();
    let mut reference = data.keys();
    reference.sort_unstable();
    let (result, sorted) = bench::measure_any(&data, job.algo, &reference, &job.opts);
    SortOutcome {
        elem: data.elem(),
        n: data.len(),
        features,
        result,
        sorted,
    }
}

async fn sort(
    State(st): State<AppState>,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
    body: Result<Bytes, BytesRejection>,
) -> Result<Response, ApiError> {
    let body = body_bytes(body)?;
    let wants_binary = accepts(&headers, "application/octet-stream");

    let job = match media_type(&headers, header::CONTENT_TYPE).as_str() {
        "application/json" => {
            let dto: SortRequestDto = parse_json(&body)?;
            let opts = RunOpts::new(dto.repeats, dto.warmup, None).map_err(ApiError::BadRequest)?;
            let input = match (dto.spec, dto.keys) {
                (Some(spec), None) => InputData::Spec(DataSpec::try_from(spec)?),
                (None, Some(keys)) => {
                    if keys.len() < 2 {
                        return Err(ApiError::BadRequest(
                            "keys must contain at least 2 elements".into(),
                        ));
                    }
                    InputData::Ready(AnyData::U32(keys))
                }
                _ => {
                    return Err(ApiError::BadRequest(
                        "provide exactly one of 'spec' or 'keys'".into(),
                    ))
                }
            };
            SortJob {
                algo: dto.algorithm,
                input,
                opts,
                return_keys: dto.return_keys.unwrap_or(false),
            }
        }
        "application/octet-stream" => {
            let q: SortQuery = match query.as_deref() {
                Some(s) if !s.is_empty() => serde_urlencoded::from_str(s)
                    .map_err(|e| ApiError::BadRequest(format!("invalid query string: {e}")))?,
                _ => SortQuery::default(),
            };
            let algo = q.algorithm.ok_or_else(|| {
                ApiError::BadRequest("query parameter 'algorithm' is required".into())
            })?;
            let opts = RunOpts::new(q.repeats, q.warmup, None).map_err(ApiError::BadRequest)?;
            SortJob {
                algo,
                input: InputData::Ready(decode_frame(&body)?),
                opts,
                return_keys: false,
            }
        }
        other => {
            return Err(ApiError::UnsupportedMediaType(format!(
                "Content-Type must be application/json or application/octet-stream, got '{other}'"
            )))
        }
    };

    let algo = job.algo;
    let return_keys = job.return_keys;
    if return_keys {
        let n = match &job.input {
            InputData::Spec(s) => s.n,
            InputData::Ready(d) => d.len(),
        };
        if n > MAX_RETURN_KEYS {
            return Err(ApiError::Unprocessable(format!(
                "return_keys is limited to n <= {MAX_RETURN_KEYS}"
            )));
        }
    }

    let guard = st.jobs.try_acquire().ok_or_else(busy_error)?;
    let out = blocking(guard, move || compute_sort(job)).await?;

    if let Some(reason) = out.result.skipped.clone() {
        return Err(if algo.max_n().map_or(false, |m| out.n > m) {
            ApiError::Unprocessable(reason)
        } else {
            ApiError::Internal(format!("{}: {reason}", algo.name()))
        });
    }
    let sorted = out
        .sorted
        .ok_or_else(|| ApiError::Internal("sorted output is missing".into()))?;

    if wants_binary {
        let median = out
            .result
            .time_ns
            .as_ref()
            .map(|t| t.median as u64)
            .unwrap_or(0);
        let mut resp = (StatusCode::OK, encode_frame(&sorted)).into_response();
        let h = resp.headers_mut();
        h.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/octet-stream"),
        );
        h.insert("x-sortlab-algorithm", HeaderValue::from_static(algo.name()));
        h.insert("x-sortlab-n", HeaderValue::from(out.n as u64));
        h.insert("x-sortlab-median-ns", HeaderValue::from(median));
        h.insert(
            "x-sortlab-comparisons",
            HeaderValue::from(out.result.comparisons.unwrap_or(0)),
        );
        return Ok(resp);
    }

    let sorted_keys = if return_keys {
        Some(sorted.keys())
    } else {
        None
    };
    Ok(Json(SortResponse {
        algorithm: algo,
        elem: out.elem,
        n: out.n,
        features: out.features,
        result: out.result,
        sorted_keys,
    })
    .into_response())
}

async fn create_experiment(
    State(st): State<AppState>,
    body: Result<Bytes, BytesRejection>,
) -> Result<Response, ApiError> {
    let body = body_bytes(body)?;
    let dto: PlanDto = parse_json(&body)?;
    let plan = build_plan(dto)?;
    let (id, total) = st.jobs.start(plan)?;
    let status_url = format!("/api/experiments/{id}");
    let created = CreatedResponse {
        results_url: format!("{status_url}/results"),
        status_url: status_url.clone(),
        id,
        state: "queued",
        total,
    };
    Ok((
        StatusCode::ACCEPTED,
        [(header::LOCATION, status_url)],
        Json(created),
    )
        .into_response())
}

async fn experiment_status(
    State(st): State<AppState>,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    Ok(Json(st.jobs.status(&id)?).into_response())
}

async fn experiment_results(
    State(st): State<AppState>,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    Ok(Json(st.jobs.results(&id)?).into_response())
}

async fn experiment_csv(
    State(st): State<AppState>,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    let csv = to_csv(&st.jobs.results(&id)?);
    Ok((
        [(header::CONTENT_TYPE, "text/csv; charset=utf-8")],
        csv,
    )
        .into_response())
}

async fn delete_experiment(
    State(st): State<AppState>,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    Ok(match st.jobs.delete(&id)? {
        DeleteOutcome::CancelRequested => (
            StatusCode::ACCEPTED,
            Json(json!({ "id": id, "state": "cancelling" })),
        )
            .into_response(),
        DeleteOutcome::Removed => StatusCode::NO_CONTENT.into_response(),
    })
}

// ───────────────────────────── transport bench ─────────────────────────────

fn compute_transport(
    spec: DataSpec,
    repeats: usize,
    algo: Algo,
) -> Result<TransportResponse, String> {
    let data = AnyData::generate(&spec);
    let elem = data.elem();

    let mut json_enc = Vec::with_capacity(repeats);
    let mut json_dec = Vec::with_capacity(repeats);
    let mut bin_enc = Vec::with_capacity(repeats);
    let mut bin_dec = Vec::with_capacity(repeats);
    let mut json_bytes = 0usize;
    let mut bin_bytes = 0usize;

    // ітерація 0 — прогрів, не враховується
    for i in 0..=repeats {
        let t = Instant::now();
        let j = black_box(data.to_json());
        let e_json = t.elapsed();

        let t = Instant::now();
        let back = black_box(
            AnyData::from_json(elem, &j).map_err(|e| format!("JSON round trip failed: {e}"))?,
        );
        let d_json = t.elapsed();
        drop(back);

        let t = Instant::now();
        let b = black_box(encode_frame(&data));
        let e_bin = t.elapsed();

        let t = Instant::now();
        let back = black_box(
            decode_frame(&b).map_err(|e| format!("binary round trip failed: {e}"))?,
        );
        let d_bin = t.elapsed();
        drop(back);

        json_bytes = j.len();
        bin_bytes = b.len();
        if i > 0 {
            json_enc.push(e_json.as_nanos() as f64);
            json_dec.push(d_json.as_nanos() as f64);
            bin_enc.push(e_bin.as_nanos() as f64);
            bin_dec.push(d_bin.as_nanos() as f64);
        }
    }

    let n = data.len();
    let mut reference = data.keys();
    reference.sort_unstable();
    let opts = RunOpts::new(Some(repeats.max(3)), Some(1), None)?;
    let (sort_result, _) = bench::measure_any(&data, algo, &reference, &opts);

    Ok(TransportResponse {
        elem,
        n,
        repeats,
        json: FormatStats {
            bytes: json_bytes,
            bytes_per_elem: json_bytes as f64 / n as f64,
            encode_ns_median: bench::median(&json_enc),
            decode_ns_median: bench::median(&json_dec),
        },
        binary: FormatStats {
            bytes: bin_bytes,
            bytes_per_elem: bin_bytes as f64 / n as f64,
            encode_ns_median: bench::median(&bin_enc),
            decode_ns_median: bench::median(&bin_dec),
        },
        size_ratio_json_over_binary: json_bytes as f64 / bin_bytes as f64,
        sort_algorithm: algo,
        sort_median_ns: sort_result.time_ns.map(|t| t.median),
    })
}

async fn transport_bench(
    State(st): State<AppState>,
    body: Result<Bytes, BytesRejection>,
) -> Result<Json<TransportResponse>, ApiError> {
    let body = body_bytes(body)?;
    let dto: TransportRequestDto = parse_json(&body)?;
    let spec = DataSpec::try_from(dto.spec)?;
    let repeats = dto.repeats.unwrap_or(10);
    if repeats == 0 || repeats > TRANSPORT_MAX_REPEATS {
        return Err(ApiError::BadRequest(format!(
            "repeats must be in 1..={TRANSPORT_MAX_REPEATS}"
        )));
    }
    if spec.n * spec.elem.mem_size() > TRANSPORT_MAX_BYTES {
        return Err(ApiError::Unprocessable(format!(
            "transport bench is limited to {TRANSPORT_MAX_BYTES} bytes of data in memory"
        )));
    }
    let algo = dto.algorithm.unwrap_or(Algo::StdUnstable);
    if algo.max_n().map_or(false, |m| spec.n > m) {
        return Err(ApiError::Unprocessable(format!(
            "n = {} exceeds the limit for {}",
            spec.n,
            algo.name()
        )));
    }

    let guard = st.jobs.try_acquire().ok_or_else(busy_error)?;
    let out = blocking(guard, move || compute_transport(spec, repeats, algo))
        .await?
        .map_err(ApiError::Internal)?;
    Ok(Json(out))
}
