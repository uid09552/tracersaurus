//! The `worker` command: parses SBOMs and sends webhook deliveries until SIGINT
//! or SIGTERM, then finishes what is under way and exits (ADR 0006 and 0028).

use std::sync::Arc;

use anyhow::Context;
use rustls::RootCertStore;
use tokio::net::TcpListener;
use tracersaurus_api::{Metrics, metrics_router};
use tracersaurus_domain::WebhookPolicy;
use tracersaurus_infrastructure::{DeliveryWorker, Retention, RetentionSchedule, SbomWorker};

use crate::{
    config::Config,
    database, tls,
    webhook_sender::{ATTEMPT_TIMEOUT, HttpWebhookSender, SystemNetwork},
    webhooks::DerivedSecrets,
};

pub async fn run(config: &Config) -> anyhow::Result<()> {
    let database = database::connect(config)?;
    let (pool, max) = database.pool.context("the worker needs a database_url")?;
    let worker = SbomWorker::new(pool.clone());
    let deliveries = DeliveryWorker::new(pool.clone(), Arc::new(webhook_sender(config)?));
    let retention = Retention::change_log(pool.clone());
    let delivery_retention = Retention::webhook_deliveries(pool.clone());
    let metrics_task = match config.metrics_bind {
        Some(address) => {
            let metrics = Arc::new(Metrics::new());
            database::register_pool_gauges(&metrics, &pool, max);
            register_counters(&metrics, &worker);
            register_delivery_counters(&metrics, &deliveries);
            register_retention_counters(
                &metrics,
                &retention,
                "change_log_purged_total",
                "Change history entries removed past their retention period.",
                "change_log_purge_failures_total",
                "Failed attempts to remove old change history.",
            );
            register_retention_counters(
                &metrics,
                &delivery_retention,
                "webhook_deliveries_purged_total",
                "Webhook deliveries and their jobs removed past their retention period.",
                "webhook_delivery_purge_failures_total",
                "Failed attempts to remove old webhook deliveries.",
            );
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
    // Apart from the jobs, so that neither waits for the other. Each batch is
    // one statement, so stopping the task leaves nothing half done.
    let retention_task =
        tokio::spawn(async move { retention.run(RetentionSchedule::default()).await });
    let delivery_retention_task =
        tokio::spawn(async move { delivery_retention.run(RetentionSchedule::default()).await });
    // A loop of its own, so that a slow receiver holds up no SBOM.
    let delivery_task = tokio::spawn(async move { deliveries.run(shutdown()).await });
    tracing::info!("SBOM worker started");
    worker.run(shutdown()).await;
    delivery_task.await.context("the delivery loop failed")?;
    retention_task.abort();
    delivery_retention_task.abort();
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

fn register_retention_counters(
    metrics: &Metrics,
    retention: &Retention,
    purged: &str,
    purged_help: &str,
    failures: &str,
    failures_help: &str,
) {
    let stats = retention.stats();
    metrics.add_gauge(purged, purged_help, move || stats.purged() as f64);
    let stats = retention.stats();
    metrics.add_gauge(failures, failures_help, move || stats.failures() as f64);
}

fn register_delivery_counters(metrics: &Metrics, deliveries: &DeliveryWorker) {
    type Read = fn(&tracersaurus_infrastructure::DeliveryStats) -> u64;
    let stats = deliveries.stats();
    for (name, help, read) in [
        (
            "webhook_deliveries_succeeded_total",
            "Webhook deliveries answered with success.",
            (|s| s.succeeded()) as Read,
        ),
        (
            "webhook_delivery_retries_total",
            "Failed delivery attempts that were queued again.",
            |s| s.retried(),
        ),
        (
            "webhook_deliveries_failed_total",
            "Webhook deliveries given up, those of switched-off webhooks included.",
            |s| s.failed(),
        ),
    ] {
        let stats = stats.clone();
        metrics.add_gauge(name, help, move || read(&stats) as f64);
    }
}

/// The sender with the operator's hosts, key and the platform's trust store.
/// Without allowed hosts no certificate authorities are needed.
fn webhook_sender(config: &Config) -> anyhow::Result<HttpWebhookSender> {
    let policy = WebhookPolicy::new(&config.webhook_allowed_hosts, &config.webhook_private_hosts)
        .map_err(anyhow::Error::msg)?;
    let roots = if policy.enabled() {
        tls::native_roots()
    } else {
        RootCertStore::empty()
    };
    HttpWebhookSender::new(
        policy,
        DerivedSecrets::from_config(config),
        roots,
        Arc::new(SystemNetwork),
        ATTEMPT_TIMEOUT,
    )
    .context(
        "webhooks need trusted certificate authorities (install CA certificates, \
         or set SSL_CERT_FILE or SSL_CERT_DIR)",
    )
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
