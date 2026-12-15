//! The `worker` command: runs the SBOM worker until SIGINT or SIGTERM, then
//! finishes the current job and exits (ADR 0006).

use std::sync::Arc;

use anyhow::Context;
use tokio::net::TcpListener;
use tracersaurus_api::{Metrics, metrics_router};
use tracersaurus_infrastructure::SbomWorker;

use crate::{config::Config, database};

pub async fn run(config: &Config) -> anyhow::Result<()> {
    let database = database::connect(config)?;
    let (pool, max) = database.pool.context("the worker needs a database_url")?;
    let worker = SbomWorker::new(pool.clone());
    let metrics_task = match config.metrics_bind {
        Some(address) => {
            let metrics = Arc::new(Metrics::new());
            database::register_pool_gauges(&metrics, &pool, max);
            register_counters(&metrics, &worker);
            let listener = TcpListener::bind(address)
                .await
                .with_context(|| format!("cannot bind metrics address {address}"))?;
            tracing::info!(%address, "metrics listener started");
            let app = metrics_router(metrics);
            Some(tokio::spawn(async move {
                if let Err(error) = axum::serve(listener, app).await {
                    tracing::error!(%error, "metrics listener failed");
                }
            }))
        }
        None => None,
    };
    tracing::info!("SBOM worker started");
    worker.run(shutdown()).await;
    if let Some(task) = metrics_task {
        task.abort();
    }
    tracing::info!("SBOM worker stopped");
    Ok(())
}

/// The counters since the worker started; a restart resets them to zero.
fn register_counters(metrics: &Metrics, worker: &SbomWorker) {
    let stats = worker.stats();
    for (name, help, read) in [
        (
            "worker_jobs_parsed_total",
            "SBOM revisions parsed and stored.",
            (|s: &tracersaurus_infrastructure::WorkerStats| s.parsed())
                as fn(&tracersaurus_infrastructure::WorkerStats) -> u64,
        ),
        (
            "worker_jobs_rejected_total",
            "SBOM revisions refused as invalid, unsupported or over a limit.",
            |s| s.rejected(),
        ),
        (
            "worker_jobs_skipped_total",
            "Jobs whose revision was no longer pending.",
            |s| s.skipped(),
        ),
        (
            "worker_jobs_retried_total",
            "Failed attempts that were queued again.",
            |s| s.retried(),
        ),
        (
            "worker_jobs_failed_total",
            "Jobs that ran out of attempts.",
            |s| s.failed(),
        ),
    ] {
        let stats = stats.clone();
        metrics.add_gauge(name, help, move || read(&stats) as f64);
    }
}

async fn shutdown() {
    let interrupt = tokio::signal::ctrl_c();
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut term) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = interrupt => {}
                _ = term.recv() => {}
            }
            return;
        }
    }
    let _ = interrupt.await;
}
