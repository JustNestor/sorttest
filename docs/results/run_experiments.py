#!/usr/bin/env python3
"""Прогін сценаріїв Q1-Q3 (зменшені версії) проти запущеного release-сервера.

Використання: SORTLAB_BASE=http://127.0.0.1:3001 python3 run_experiments.py
Результати (JSON) пишуться поруч із скриптом: q1-grid.json, q2-scaling.json, q3-elem.json.
Сервер паралельно зберігає їх у runs/{id}/ (SORTLAB_RUNS_DIR).
"""
import json, os, time, urllib.request
from pathlib import Path

BASE = os.environ.get("SORTLAB_BASE", "http://127.0.0.1:3001")
ALGOS = ["merge", "quick", "heap", "std_unstable", "std_stable"]
OUT = Path(__file__).parent

def call(method, path, body=None):
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(BASE + path, data=data, method=method,
                                 headers={"Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=120) as r:
        return json.loads(r.read() or b"{}") if r.status != 204 else {}

def run(name, profiles):
    print(f"== {name}: {len(profiles)} клітинок", flush=True)
    created = call("POST", "/api/experiments",
                   {"profiles": profiles, "algorithms": ALGOS, "repeats": 7, "warmup": 2,
                    "baseline": "std_unstable"})
    eid = created["id"]
    while True:
        st = call("GET", f"/api/experiments/{eid}")
        print(f"  {st['state']} {st['done']}/{st['total']}", flush=True)
        if st["state"] not in ("queued", "running"):
            break
        time.sleep(2)
    results = call("GET", f"/api/experiments/{eid}/results")
    assert results["machine"]["build"] == "release", "сервер не release!"
    (OUT / f"{name}.json").write_text(json.dumps(results, ensure_ascii=False, indent=1))
    print(f"  -> {name}.json (id={eid})", flush=True)

def spec(elem, n, pattern, card=None, pert=None, seed=42):
    s = {"elem": elem, "n": n, "seed": seed,
         "segments": [{"pattern": pattern, "fraction": 1.0}]}
    if card is not None: s["cardinality"] = card
    if pert is not None: s["perturbation_ratio"] = pert
    return s

def grid_profiles():
    out = []
    for k in (None, 1000, 10):
        for pct in (0, 50, 100):
            segs = ([{"pattern": "random", "fraction": 1.0}] if pct == 0 else
                    [{"pattern": "sorted", "fraction": 1.0}] if pct == 100 else
                    [{"pattern": "sorted", "fraction": pct/100}, {"pattern": "random", "fraction": 1-pct/100}])
            s = {"elem": "u32", "n": 50000, "seed": 42, "segments": segs}
            if k is not None: s["cardinality"] = k
            out.append({"label": f"u32 · n=50k · k={k or 'distinct'} · sorted={pct}%", "spec": s})
    return out

def scaling_profiles():
    out = []
    for pat, pert, lab in [("random", None, "random"), ("sorted", None, "sorted"),
                           ("reversed", None, "reversed"), ("nearly_sorted", 0.01, "nearly1"),
                           ("nearly_sorted", 0.05, "nearly5"), ("sorted", None, "runs16")]:
        # runs16 реалізовано окремо нижче через run_length
        for n in (1000, 10000, 100000):
            s = spec("u32", n, pat, pert=pert)
            if lab == "runs16":
                s["segments"] = [{"pattern": "sorted", "fraction": 1.0, "run_length": 16}]
            out.append({"label": f"u32 · n={n} · {lab} · distinct", "spec": s})
    return out

def elem_profiles():
    out = []
    for elem in ("u32", "pair", "record128"):
        for pat, pert, lab in [("random", None, "random"), ("nearly_sorted", 0.01, "nearly1")]:
            for k in (None, 10):
                s = spec(elem, 50000, pat, card=k, pert=pert)
                out.append({"label": f"{elem} · n=50k · {lab} · k={k or 'distinct'}", "spec": s})
    return out

if __name__ == "__main__":
    run("q1-grid", grid_profiles())
    run("q2-scaling", scaling_profiles())
    run("q3-elem", elem_profiles())
    print("готово")
