//! The `worker` command: runs the SBOM worker until SIGINT or SIGTERM, then
//! finishes the current job and exits (ADR 0006).

use anyhow::Context;
use tracersaurus_infrastructure::SbomWorker;

use crate::{config::Config, database};

pub async fn run(config: &Config) -> anyhow::Result<()> {
    let database = database::connect(config)?;
    let (pool, _) = database.pool.context("the worker needs a database_url")?;
    tracing::info!("SBOM worker started");
    SbomWorker::new(pool).run(shutdown()).await;
    tracing::info!("SBOM worker stopped");
    Ok(())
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
