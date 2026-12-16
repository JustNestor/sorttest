//! Інтеграційні тести API: сервер викликається як чорна скринька через `oneshot`.

use std::time::Duration;

use axum::body::Body;
use axum::http::{header, HeaderMap, Method, Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sortlab::api::{decode_frame, encode_frame, router, AppState, MAX_BODY};
use sortlab::data::{default_segments, AnyData, DataSpec, ElemType};
use sortlab::jobs::JobManager;
use tower::ServiceExt;

// ───────────────────────────── helpers ─────────────────────────────

fn app() -> Router {
    router(AppState {
        jobs: JobManager::new(None),
    })
}

async fn send(app: &Router, req: Request<Body>) -> (StatusCode, HeaderMap, Vec<u8>) {
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let headers = resp.headers().clone();
    let bytes = resp
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes()
        .to_vec();
    (status, headers, bytes)
}

fn json_req(method: Method, uri: &str, body: &Value) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

fn get_req(uri: &str) -> Request<Body> {
    Request::builder().uri(uri).body(Body::empty()).unwrap()
}

fn delete_req(uri: &str) -> Request<Body> {
    Request::builder()
        .method(Method::DELETE)
        .uri(uri)
        .body(Body::empty())
        .unwrap()
}

fn parse(bytes: &[u8]) -> Value {
    serde_json::from_slice(bytes).expect("response is not valid JSON")
}

fn assert_error(status: StatusCode, body: &[u8], expected: StatusCode, code: &str) {
    assert_eq!(status, expected, "body: {}", String::from_utf8_lossy(body));
    let v = parse(body);
    assert_eq!(v["code"], code);
    assert!(v["message"].is_string());
    assert!(v["request_id"].as_str().unwrap().starts_with("req-"));
}

fn small_spec(n: u64) -> Value {
    json!({ "elem": "u32", "n": n, "seed": 7 })
}

async fn wait_for_end(app: &Router, id: &str) -> Value {
    for _ in 0..1200 {
        let (s, _, b) = send(app, get_req(&format!("/api/experiments/{id}"))).await;
        assert_eq!(s, StatusCode::OK);
        let v = parse(&b);
        let state = v["state"].as_str().unwrap().to_string();
        if state != "queued" && state != "running" {
            return v;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("experiment did not finish in time");
}

// ───────────────────────────── прості ендпоінти ─────────────────────────────

#[tokio::test]
async fn health_is_ok() {
    let app = app();
    let (s, _, b) = send(&app, get_req("/api/health")).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(parse(&b)["status"], "ok");
}

#[tokio::test]
async fn algorithms_lists_all_seven() {
    let app = app();
    let (s, _, b) = send(&app, get_req("/api/algorithms")).await;
    assert_eq!(s, StatusCode::OK);
    let v = parse(&b);
    let list = v.as_array().unwrap();
    assert_eq!(list.len(), 7);
    let merge = list.iter().find(|a| a["name"] == "merge").unwrap();
    assert_eq!(merge["stable"], true);
    assert_eq!(merge["extra_memory"], "O(n)");
    let radix = list.iter().find(|a| a["name"] == "radix").unwrap();
    assert_eq!(radix["stable"], true);
    assert_eq!(radix["counts_moves"], true);
}

#[tokio::test]
async fn unknown_route_is_json_404() {
    let app = app();
    let (s, _, b) = send(&app, get_req("/api/nope")).await;
    assert_error(s, &b, StatusCode::NOT_FOUND, "not_found");
}

// ───────────────────────────── /api/data/features ─────────────────────────────

#[tokio::test]
async fn features_are_deterministic() {
    let app = app();
    let spec = json!({
        "elem": "pair", "n": 1000, "seed": 5, "cardinality": 10,
        "segments": [
            { "pattern": "sorted", "fraction": 0.5, "run_length": 16 },
            { "pattern": "random", "fraction": 0.5 }
        ]
    });
    let (s1, _, b1) = send(&app, json_req(Method::POST, "/api/data/features", &spec)).await;
    let (s2, _, b2) = send(&app, json_req(Method::POST, "/api/data/features", &spec)).await;
    assert_eq!(s1, StatusCode::OK);
    assert_eq!(s2, StatusCode::OK);
    let (v1, v2) = (parse(&b1), parse(&b2));
    assert_eq!(v1, v2);
    assert_eq!(v1["features"]["n"], 1000);
    assert!(v1["features"]["distinct"].as_u64().unwrap() <= 10);
    assert!(v1["features"]["runs"].as_u64().unwrap() > 1);
}

#[tokio::test]
async fn invalid_specs_are_rejected() {
    let app = app();
    let post = |body: Value| json_req(Method::POST, "/api/data/features", &body);

    // сума часток != 1
    let bad_sum = json!({ "elem": "u32", "n": 100,
        "segments": [{ "pattern": "random", "fraction": 0.5 }] });
    let (s, _, b) = send(&app, post(bad_sum)).await;
    assert_error(s, &b, StatusCode::BAD_REQUEST, "bad_request");

    // n < 2
    let (s, _, b) = send(&app, post(small_spec(1))).await;
    assert_error(s, &b, StatusCode::BAD_REQUEST, "bad_request");

    // невідомий тип елемента
    let (s, _, b) = send(&app, post(json!({ "elem": "f64", "n": 10 }))).await;
    assert_error(s, &b, StatusCode::BAD_REQUEST, "bad_request");

    // невідоме поле
    let (s, _, b) = send(&app, post(json!({ "elem": "u32", "n": 10, "typo": 1 }))).await;
    assert_error(s, &b, StatusCode::BAD_REQUEST, "bad_request");

    // кардинальність більша за n -> 422
    let (s, _, b) = send(
        &app,
        post(json!({ "elem": "u32", "n": 10, "cardinality": 11 })),
    )
    .await;
    assert_error(s, &b, StatusCode::UNPROCESSABLE_ENTITY, "unprocessable");

    // надто великий n -> 422
    let (s, _, b) = send(&app, post(small_spec(9_999_999_999))).await;
    assert_error(s, &b, StatusCode::UNPROCESSABLE_ENTITY, "unprocessable");

    // зламаний JSON
    let req = Request::builder()
        .method(Method::POST)
        .uri("/api/data/features")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from("{not json"))
        .unwrap();
    let (s, _, b) = send(&app, req).await;
    assert_error(s, &b, StatusCode::BAD_REQUEST, "bad_request");
}

#[tokio::test]
async fn oversized_body_is_413() {
    let app = app();
    let req = Request::builder()
        .method(Method::POST)
        .uri("/api/data/features")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(vec![b' '; MAX_BODY + 1]))
        .unwrap();
    let (s, _, b) = send(&app, req).await;
    assert_error(s, &b, StatusCode::PAYLOAD_TOO_LARGE, "payload_too_large");
}

// ───────────────────────────── /api/sort ─────────────────────────────

#[tokio::test]
async fn sort_with_json_spec() {
    let app = app();
    let body = json!({
        "algorithm": "merge", "spec": small_spec(2000),
        "repeats": 3, "warmup": 1, "return_keys": true
    });
    let (s, _, b) = send(&app, json_req(Method::POST, "/api/sort", &body)).await;
    assert_eq!(s, StatusCode::OK, "{}", String::from_utf8_lossy(&b));
    let v = parse(&b);
    assert_eq!(v["algorithm"], "merge");
    assert_eq!(v["n"], 2000);
    assert!(v["result"]["comparisons"].as_u64().unwrap() > 0);
    assert_eq!(v["result"]["samples_ns"].as_array().unwrap().len(), 3);
    let keys = v["sorted_keys"].as_array().unwrap();
    assert_eq!(keys.len(), 2000);
    assert!(keys
        .windows(2)
        .all(|w| w[0].as_u64().unwrap() <= w[1].as_u64().unwrap()));
}

#[tokio::test]
async fn sort_with_raw_keys() {
    let app = app();
    let body = json!({ "algorithm": "heap", "keys": [5, 3, 9, 1, 1, 7], "repeats": 1, "warmup": 0,
        "return_keys": true });
    let (s, _, b) = send(&app, json_req(Method::POST, "/api/sort", &body)).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(parse(&b)["sorted_keys"], json!([1, 1, 3, 5, 7, 9]));
}

#[tokio::test]
async fn sort_rejects_bad_requests() {
    let app = app();

    let unknown = json!({ "algorithm": "bogo", "spec": small_spec(10) });
    let (s, _, b) = send(&app, json_req(Method::POST, "/api/sort", &unknown)).await;
    assert_error(s, &b, StatusCode::BAD_REQUEST, "bad_request");

    let neither = json!({ "algorithm": "merge" });
    let (s, _, b) = send(&app, json_req(Method::POST, "/api/sort", &neither)).await;
    assert_error(s, &b, StatusCode::BAD_REQUEST, "bad_request");

    let both = json!({ "algorithm": "merge", "spec": small_spec(10), "keys": [1, 2] });
    let (s, _, b) = send(&app, json_req(Method::POST, "/api/sort", &both)).await;
    assert_error(s, &b, StatusCode::BAD_REQUEST, "bad_request");

    // insertion sort не запускається на надто великому n -> 422
    let big = json!({ "algorithm": "insertion", "spec": small_spec(60_000), "repeats": 1 });
    let (s, _, b) = send(&app, json_req(Method::POST, "/api/sort", &big)).await;
    assert_error(s, &b, StatusCode::UNPROCESSABLE_ENTITY, "unprocessable");

    // text/plain -> 415
    let req = Request::builder()
        .method(Method::POST)
        .uri("/api/sort")
        .header(header::CONTENT_TYPE, "text/plain")
        .body(Body::from("hello"))
        .unwrap();
    let (s, _, b) = send(&app, req).await;
    assert_error(
        s,
        &b,
        StatusCode::UNSUPPORTED_MEDIA_TYPE,
        "unsupported_media_type",
    );
}

#[tokio::test]
async fn binary_round_trip_for_every_element_type() {
    let app = app();
    for elem in [ElemType::U32, ElemType::Pair, ElemType::Record128] {
        let spec = DataSpec {
            elem,
            n: 3000,
            segments: default_segments(),
            cardinality: Some(50),
            perturbation_ratio: 0.0,
            seed: 9,
        };
        let data = AnyData::generate(&spec);
        let req = Request::builder()
            .method(Method::POST)
            .uri("/api/sort?algorithm=heap&repeats=1&warmup=0")
            .header(header::CONTENT_TYPE, "application/octet-stream")
            .header(header::ACCEPT, "application/octet-stream")
            .body(Body::from(encode_frame(&data)))
            .unwrap();
        let (s, h, b) = send(&app, req).await;
        assert_eq!(
            s,
            StatusCode::OK,
            "{elem:?}: {}",
            String::from_utf8_lossy(&b)
        );
        assert!(h.contains_key("x-sortlab-comparisons"));
        assert_eq!(h["x-sortlab-n"], "3000");

        let sorted = decode_frame(&b).unwrap();
        assert_eq!(sorted.elem(), elem);
        let keys = sorted.keys();
        assert!(keys.windows(2).all(|w| w[0] <= w[1]), "{elem:?}");
        let mut expected = data.keys();
        expected.sort_unstable();
        assert_eq!(keys, expected);
    }
}

#[tokio::test]
async fn binary_request_can_return_json_metrics() {
    let app = app();
    let data = AnyData::U32((0..500).rev().collect());
    let req = Request::builder()
        .method(Method::POST)
        .uri("/api/sort?algorithm=quick&repeats=1&warmup=0")
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .body(Body::from(encode_frame(&data)))
        .unwrap();
    let (s, _, b) = send(&app, req).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(parse(&b)["algorithm"], "quick");
}

#[tokio::test]
async fn corrupted_binary_frames_are_rejected() {
    let app = app();
    let frame = encode_frame(&AnyData::U32(vec![3, 1, 2, 5, 4]));

    let mut truncated = frame.clone();
    truncated.pop();
    let mut bad_magic = frame.clone();
    bad_magic[0] = b'X';
    let mut bad_version = frame.clone();
    bad_version[3] = 99;
    let mut bad_type = frame.clone();
    bad_type[4] = 42;

    for (name, body) in [
        ("truncated", truncated),
        ("bad magic", bad_magic),
        ("bad version", bad_version),
        ("bad type", bad_type),
        ("too short", vec![1, 2, 3]),
    ] {
        let req = Request::builder()
            .method(Method::POST)
            .uri("/api/sort?algorithm=merge")
            .header(header::CONTENT_TYPE, "application/octet-stream")
            .body(Body::from(body))
            .unwrap();
        let (s, _, b) = send(&app, req).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{name}");
        assert_eq!(parse(&b)["code"], "bad_request", "{name}");
    }

    // відсутній параметр algorithm
    let req = Request::builder()
        .method(Method::POST)
        .uri("/api/sort")
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .body(Body::from(frame))
        .unwrap();
    let (s, _, b) = send(&app, req).await;
    assert_error(s, &b, StatusCode::BAD_REQUEST, "bad_request");
}

// ───────────────────────────── експерименти ─────────────────────────────

fn tiny_plan() -> Value {
    json!({
        "algorithms": ["merge", "quick", "heap"],
        "repeats": 1, "warmup": 0,
        "profiles": [
            { "label": "random", "spec": { "elem": "u32", "n": 500, "seed": 1 } },
            { "label": "sorted", "spec": { "elem": "u32", "n": 500, "seed": 1,
                "segments": [{ "pattern": "sorted", "fraction": 1.0 }] } },
            { "label": "pair, few keys", "spec": { "elem": "pair", "n": 300, "seed": 2,
                "cardinality": 10 } }
        ]
    })
}

#[tokio::test]
async fn experiment_lifecycle() {
    let app = app();
    let (s, h, b) = send(
        &app,
        json_req(Method::POST, "/api/experiments", &tiny_plan()),
    )
    .await;
    assert_eq!(s, StatusCode::ACCEPTED, "{}", String::from_utf8_lossy(&b));
    let created = parse(&b);
    let id = created["id"].as_str().unwrap().to_string();
    assert_eq!(created["total"], 3);
    assert_eq!(
        h[header::LOCATION].to_str().unwrap(),
        format!("/api/experiments/{id}")
    );

    let end = wait_for_end(&app, &id).await;
    assert_eq!(end["state"], "done");
    assert_eq!(end["done"], 3);

    let (s, _, b) = send(&app, get_req(&format!("/api/experiments/{id}/results"))).await;
    assert_eq!(s, StatusCode::OK);
    let results = parse(&b);
    let cells = results["cells"].as_array().unwrap();
    assert_eq!(cells.len(), 3);
    assert_eq!(cells[2]["label"], "pair, few keys");
    assert_eq!(cells[0]["results"].as_array().unwrap().len(), 3);
    assert!(results["machine"]["build"].is_string());

    let (s, h, b) = send(&app, get_req(&format!("/api/experiments/{id}/results.csv"))).await;
    assert_eq!(s, StatusCode::OK);
    assert!(h[header::CONTENT_TYPE]
        .to_str()
        .unwrap()
        .starts_with("text/csv"));
    let csv = String::from_utf8(b).unwrap();
    assert_eq!(csv.lines().count(), 1 + 3 * 3);
    assert!(csv.contains("\"pair, few keys\""));

    // завершену задачу DELETE прибирає
    let (s, _, _) = send(&app, delete_req(&format!("/api/experiments/{id}"))).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _, b) = send(&app, get_req(&format!("/api/experiments/{id}"))).await;
    assert_error(s, &b, StatusCode::NOT_FOUND, "not_found");
}

#[tokio::test]
async fn unknown_experiment_is_404() {
    let app = app();
    for uri in [
        "/api/experiments/nope",
        "/api/experiments/nope/results",
        "/api/experiments/nope/results.csv",
    ] {
        let (s, _, b) = send(&app, get_req(uri)).await;
        assert_error(s, &b, StatusCode::NOT_FOUND, "not_found");
    }
    let (s, _, b) = send(&app, delete_req("/api/experiments/nope")).await;
    assert_error(s, &b, StatusCode::NOT_FOUND, "not_found");
}

#[tokio::test]
async fn invalid_plans_are_rejected() {
    let app = app();
    let post = |body: Value| json_req(Method::POST, "/api/experiments", &body);

    let (s, _, b) = send(&app, post(json!({ "profiles": [] }))).await;
    assert_error(s, &b, StatusCode::BAD_REQUEST, "bad_request");

    let bad_algo = json!({ "algorithms": ["bogo"],
        "profiles": [{ "spec": { "elem": "u32", "n": 100 } }] });
    let (s, _, b) = send(&app, post(bad_algo)).await;
    assert_error(s, &b, StatusCode::BAD_REQUEST, "bad_request");

    let bad_repeats = json!({ "repeats": 0,
        "profiles": [{ "spec": { "elem": "u32", "n": 100 } }] });
    let (s, _, b) = send(&app, post(bad_repeats)).await;
    assert_error(s, &b, StatusCode::BAD_REQUEST, "bad_request");

    let unrealizable = json!({ "profiles": [
        { "spec": { "elem": "u32", "n": 100 } },
        { "spec": { "elem": "u32", "n": 10, "cardinality": 99 } }
    ] });
    let (s, _, b) = send(&app, post(unrealizable)).await;
    assert_error(s, &b, StatusCode::UNPROCESSABLE_ENTITY, "unprocessable");
    assert!(parse(&b)["message"]
        .as_str()
        .unwrap()
        .contains("profiles[1]"));
}

#[tokio::test]
async fn second_experiment_while_busy_is_409_and_cancel_works() {
    let app = app();
    let plan = json!({
        "algorithms": ["merge", "heap"], "repeats": 3, "warmup": 0,
        "profiles": (0..10).map(|i| json!({
            "label": format!("p{i}"),
            "spec": { "elem": "u32", "n": 50_000, "seed": i }
        })).collect::<Vec<_>>()
    });
    let (s, _, b) = send(&app, json_req(Method::POST, "/api/experiments", &plan)).await;
    assert_eq!(s, StatusCode::ACCEPTED);
    let id = parse(&b)["id"].as_str().unwrap().to_string();

    // поки задача виконується: і другий експеримент, і синхронний вимір дають 409
    let (s, _, b) = send(&app, json_req(Method::POST, "/api/experiments", &plan)).await;
    assert_error(s, &b, StatusCode::CONFLICT, "conflict");
    let sort = json!({ "algorithm": "merge", "spec": small_spec(100), "repeats": 1 });
    let (s, _, b) = send(&app, json_req(Method::POST, "/api/sort", &sort)).await;
    assert_error(s, &b, StatusCode::CONFLICT, "conflict");

    // результати недоступні, доки задача активна
    let (s, _, _) = send(&app, get_req(&format!("/api/experiments/{id}/results"))).await;
    assert!(s == StatusCode::CONFLICT || s == StatusCode::OK);

    // скасування: 202, якщо ще виконується, інакше задача вже завершилась
    let (s, _, _) = send(&app, delete_req(&format!("/api/experiments/{id}"))).await;
    assert!(
        s == StatusCode::ACCEPTED || s == StatusCode::NO_CONTENT,
        "{s}"
    );
    if s == StatusCode::ACCEPTED {
        let end = wait_for_end(&app, &id).await;
        let state = end["state"].as_str().unwrap();
        assert!(state == "cancelled" || state == "done", "{state}");
    }
}

// ───────────────────────────── детермінізм і golden ─────────────────────────────

/// Лише детерміновані поля: ознаки даних і лічильники (без часів).
async fn deterministic_projection(app: &Router) -> Value {
    let (s, _, b) = send(
        app,
        json_req(Method::POST, "/api/experiments", &tiny_plan()),
    )
    .await;
    assert_eq!(s, StatusCode::ACCEPTED);
    let id = parse(&b)["id"].as_str().unwrap().to_string();
    assert_eq!(wait_for_end(app, &id).await["state"], "done");

    let (_, _, b) = send(app, get_req(&format!("/api/experiments/{id}/results"))).await;
    let results = parse(&b);
    let cells: Vec<Value> = results["cells"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            let algos: Vec<Value> = c["results"]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| {
                    json!({
                        "algorithm": r["algorithm"],
                        "comparisons": r["comparisons"],
                        "moves": r["moves"],
                    })
                })
                .collect();
            json!({ "label": c["label"], "features": c["features"], "algorithms": algos })
        })
        .collect();
    json!({ "cells": cells })
}

#[tokio::test]
async fn same_plan_gives_same_features_and_counters() {
    let app = app();
    let first = deterministic_projection(&app).await;
    let second = deterministic_projection(&app).await;
    assert_eq!(first, second);
}

/// Golden-файл створюється при першому запуску (або з `UPDATE_GOLDEN=1`),
/// далі будь-яка зміна детермінованої поведінки видна як розбіжність.
#[tokio::test]
async fn golden_projection() {
    let app = app();
    let actual = deterministic_projection(&app).await;

    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/small_plan.json");
    let update = std::env::var("UPDATE_GOLDEN").is_ok();
    match std::fs::read_to_string(path) {
        Ok(text) if !update => {
            let expected: Value = serde_json::from_str(&text).expect("golden file is not JSON");
            assert_eq!(
                actual, expected,
                "behaviour changed; rerun with UPDATE_GOLDEN=1 if the change is intended"
            );
        }
        _ => {
            std::fs::create_dir_all(std::path::Path::new(path).parent().unwrap()).unwrap();
            std::fs::write(path, serde_json::to_string_pretty(&actual).unwrap()).unwrap();
            eprintln!("golden file written to {path}");
        }
    }
}

// ───────────────────────────── transport bench ─────────────────────────────

#[tokio::test]
async fn transport_bench_compares_formats() {
    let app = app();
    let body = json!({ "spec": { "elem": "record128", "n": 500, "seed": 3 }, "repeats": 2 });
    let (s, _, b) = send(&app, json_req(Method::POST, "/api/transport/bench", &body)).await;
    assert_eq!(s, StatusCode::OK, "{}", String::from_utf8_lossy(&b));
    let v = parse(&b);
    assert_eq!(v["n"], 500);
    // бінарний: 16 байт заголовка + 500 * 128
    assert_eq!(v["binary"]["bytes"], 16 + 500 * 128);
    assert!(v["json"]["bytes"].as_u64().unwrap() > v["binary"]["bytes"].as_u64().unwrap());
    assert!(v["size_ratio_json_over_binary"].as_f64().unwrap() > 1.0);
    assert_eq!(v["sort_algorithm"], "std_unstable");
}

#[tokio::test]
async fn transport_bench_rejects_bad_input() {
    let app = app();
    let zero = json!({ "spec": small_spec(100), "repeats": 0 });
    let (s, _, b) = send(&app, json_req(Method::POST, "/api/transport/bench", &zero)).await;
    assert_error(s, &b, StatusCode::BAD_REQUEST, "bad_request");

    let big = json!({ "spec": { "elem": "record128", "n": 1_000_000 } });
    let (s, _, b) = send(&app, json_req(Method::POST, "/api/transport/bench", &big)).await;
    assert_error(s, &b, StatusCode::UNPROCESSABLE_ENTITY, "unprocessable");
}
