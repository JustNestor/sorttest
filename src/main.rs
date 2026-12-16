use std::path::PathBuf;

use sortlab::api::{router, AppState};
use sortlab::jobs::JobManager;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("sortlab=info,tower_http=info")),
        )
        .init();

    let addr = std::env::var("SORTLAB_ADDR").unwrap_or_else(|_| "127.0.0.1:3000".to_string());
    let runs_dir = std::env::var("SORTLAB_RUNS_DIR").unwrap_or_else(|_| "runs".to_string());

    if cfg!(debug_assertions) {
        tracing::warn!("debug build: timings are NOT representative, use `cargo run --release`");
    }

    let state = AppState {
        jobs: JobManager::new(Some(PathBuf::from(runs_dir))),
    };
    let app = router(state);

    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .unwrap_or_else(|e| panic!("cannot bind {addr}: {e}"));
    tracing::info!("listening on http://{addr}");

    axum::serve(listener, app).await.expect("server error");
}
