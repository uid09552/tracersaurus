//! Runs the HTTP server with graceful shutdown.

use std::{
    future::{Future, IntoFuture},
    net::SocketAddr,
    pin::pin,
    sync::Arc,
    time::Duration,
};

use anyhow::Context;
use axum::{Router, extract::connect_info::IntoMakeServiceWithConnectInfo};
use tokio::{net::TcpListener, signal, sync::oneshot};
use tracersaurus_api::{
    Limits, McpOptions, Metrics, Secured, TrainApi, api_key_routes, dependency_graph_routes,
    dependency_routes, dependents_routes, docs_routes, history_routes, metrics_router,
    package_routes, package_tag_routes, project_routes, release_overview_routes, release_routes,
    router_dev_mode, router_observed, sbom_routes, schedule_routes, service_routes, sprint_routes,
    stage_event_routes, stage_routes, stage_rule_routes, staging_routes, train_routes,
    v1_with_mcp_options, version_routes, webhook_routes,
};

use tracersaurus_application::{
    api_keys::ApiKeys,
    dependencies::Dependencies,
    dependency_graph::DependencyGraphs,
    dependents::Dependents,
    history::History,
    package_search::PackageSearch,
    package_tags::PackageTags,
    packages::Packages,
    projects::Projects,
    quotas::{QuotaLimits, Quotas},
    release_overview::ReleaseOverview,
    releases::Releases,
    sboms::Sboms,
    schedule::Schedule,
    services::Services,
    sprints::Sprints,
    stage_events::StageEvents,
    stage_rules::StageRules,
    stages::Stages,
    staging_board::StagingBoard,
    trains::Trains,
    versions::Versions,
    webhooks::Webhooks,
};
use tracersaurus_domain::{Role, WebhookPolicy};
use tracersaurus_infrastructure::{
    OsKeyGenerator, PgApiKeyRepository, PgDependencyRepository, PgDependentRepository,
    PgGraphRepository, PgHistoryRepository, PgPackageRepository, PgPackageSearchRepository,
    PgProjectRepository, PgQuotaUsage, PgReleaseOverviewRepository, PgReleaseRepository,
    PgSbomRepository, PgScheduleRepository, PgServiceRepository, PgSprintRepository,
    PgStageEventRepository, PgStageRepository, PgStageRuleRepository, PgStagingBoardRepository,
    PgTrainRepository, PgVersionRepository, PgWebhookRepository, SystemClock, TracingAuditLog, db,
};

use crate::{auth, config::Config, database, devmode, webhooks::DerivedSecrets};

/// `dev` is the role of the dev user when `--dev-mode` is on.
pub async fn serve(config: Config, dev: Option<Role>) -> anyhow::Result<()> {
    let dev_mode = dev.is_some();
    // Before anything is bound or opened.
    let _dev_warnings = if dev_mode {
        devmode::check_safeguards(&config)?;
        devmode::ensure_demo_tenant(devmode::repository(&config)?).await?;
        Some(devmode::spawn_warnings())
    } else {
        None
    };
    let limits = Limits {
        max_body_bytes: config.max_body_bytes,
        max_upload_bytes: Limits::default().max_upload_bytes,
        request_timeout: Duration::from_secs(config.request_timeout_secs),
        max_concurrent_requests: config.max_concurrent_requests,
        rate_limit_per_minute: config.rate_limit_per_minute,
    };
    let database = database::connect(&config)?;
    let metrics = Arc::new(Metrics::new());
    if let Some((pool, max)) = &database.pool {
        database::register_pool_gauges(&metrics, pool, *max);
    }
    let metrics_task = match config.metrics_bind {
        Some(address) => {
            let listener = TcpListener::bind(address)
                .await
                .with_context(|| format!("cannot bind metrics address {address}"))?;
            tracing::info!(%address, "metrics listener started");
            let app = metrics_router(metrics.clone());
            Some(tokio::spawn(async move {
                if let Err(error) = axum::serve(listener, app).await {
                    tracing::error!(%error, "metrics listener failed");
                }
            }))
        }
        None => None,
    };
    let listener = TcpListener::bind(config.bind)
        .await
        .with_context(|| format!("cannot bind {}", config.bind))?;
    tracing::info!(address = %config.bind, "server started");

    let (authentication, mcp_authentication) =
        auth::authentication(&config, database.pool.as_ref().map(|(p, _)| p), dev).await?;
    let extra = match database.pool.as_ref() {
        Some((pool, _)) => {
            let quotas = Arc::new(Quotas::new(
                Arc::new(PgQuotaUsage::new(pool.clone())),
                QuotaLimits {
                    projects: config.quota_projects,
                    services: config.quota_services,
                    sboms: config.quota_sboms,
                    sbom_bytes: config.quota_sbom_bytes,
                },
            ));
            let events = Arc::new(StageEvents::new(
                Arc::new(PgStageEventRepository::new(pool.clone())),
                Arc::new(SystemClock),
                Arc::new(TracingAuditLog),
            ));
            let versions = Arc::new(Versions::new(
                Arc::new(PgVersionRepository::new(pool.clone())),
                Arc::new(SystemClock),
                Arc::new(TracingAuditLog),
            ));
            let trains = Arc::new(Trains::new(
                Arc::new(PgTrainRepository::new(pool.clone())),
                Arc::new(PgStageEventRepository::new(pool.clone())),
                Arc::new(SystemClock),
                Arc::new(TracingAuditLog),
            ));
            api_key_routes(Arc::new(ApiKeys::new(
                Arc::new(PgApiKeyRepository::new(pool.clone())),
                Arc::new(OsKeyGenerator),
                Arc::new(SystemClock),
                Arc::new(TracingAuditLog),
            )))
            .merge(project_routes(Arc::new(
                Projects::new(
                    Arc::new(PgProjectRepository::new(pool.clone())),
                    Arc::new(SystemClock),
                    Arc::new(TracingAuditLog),
                )
                .with_quotas(quotas.clone()),
            )))
            .merge(stage_routes(Arc::new(Stages::new(
                Arc::new(PgStageRepository::new(pool.clone())),
                Arc::new(SystemClock),
                Arc::new(TracingAuditLog),
            ))))
            .merge(service_routes(Arc::new(
                Services::new(
                    Arc::new(PgServiceRepository::new(pool.clone())),
                    Arc::new(SystemClock),
                    Arc::new(TracingAuditLog),
                )
                .with_quotas(quotas.clone()),
            )))
            .merge(history_routes(Arc::new(History::new(Arc::new(
                PgHistoryRepository::new(pool.clone()),
            )))))
            .merge(version_routes(versions.clone(), events.clone()))
            .merge(release_routes(
                Arc::new(
                    Releases::new(
                        Arc::new(PgReleaseRepository::new(pool.clone())),
                        Arc::new(SystemClock),
                        Arc::new(TracingAuditLog),
                    )
                    .with_quotas(quotas.clone()),
                ),
                events.clone(),
            ))
            .merge(train_routes(TrainApi {
                trains,
                versions,
                events: events.clone(),
            }))
            .merge(schedule_routes(Arc::new(Schedule::new(
                Arc::new(PgScheduleRepository::new(pool.clone())),
                Arc::new(SystemClock),
            ))))
            .merge(release_overview_routes(Arc::new(ReleaseOverview::new(
                Arc::new(PgReleaseOverviewRepository::new(pool.clone())),
                Arc::new(SystemClock),
            ))))
            .merge(staging_routes(Arc::new(StagingBoard::new(
                Arc::new(PgStageRepository::new(pool.clone())),
                Arc::new(PgStagingBoardRepository::new(pool.clone())),
            ))))
            .merge(webhook_routes(Arc::new(webhooks(&config, pool)?)))
            .merge(stage_event_routes(events.clone()))
            .merge(stage_rule_routes(Arc::new(StageRules::new(
                Arc::new(PgStageRuleRepository::new(pool.clone())),
                Arc::new(TracingAuditLog),
            ))))
            .merge(sprint_routes(Arc::new(Sprints::new(
                Arc::new(PgSprintRepository::new(pool.clone())),
                Arc::new(SystemClock),
                Arc::new(TracingAuditLog),
            ))))
            .merge(package_routes(Arc::new(PackageSearch::new(Arc::new(
                PgPackageSearchRepository::new(pool.clone()),
            )))))
            .merge(package_tag_routes(Arc::new(PackageTags::new(
                Arc::new(PgPackageSearchRepository::new(pool.clone())),
                Arc::new(TracingAuditLog),
            ))))
            .merge(sbom_routes(Arc::new(
                Sboms::new(
                    Arc::new(PgSbomRepository::new(pool.clone())),
                    Arc::new(TracingAuditLog),
                )
                .with_quotas(quotas.clone()),
            )))
            .merge(dependency_graph_routes(Arc::new(DependencyGraphs::new(
                Arc::new(PgGraphRepository::new(pool.clone())),
            ))))
            .merge(dependents_routes(Arc::new(Dependents::new(
                Arc::new(PgDependentRepository::new(pool.clone())),
                events.clone(),
            ))))
            .merge(dependency_routes(Arc::new(Dependencies::new(
                Arc::new(PgDependencyRepository::new(pool.clone())),
                Packages::new(Arc::new(PgPackageRepository::new(pool.clone()))),
                Arc::new(SystemClock),
                Arc::new(TracingAuditLog),
            ))))
        }
        None => Secured::new(),
    };
    let routes = v1_with_mcp_options(
        authentication,
        extra.with_write_limit(config.write_rate_per_minute),
        McpOptions {
            authentication: mcp_authentication,
            rate_per_minute: config.mcp_rate_per_minute,
        },
    );
    let routes = routes.merge(docs_routes());
    let router = if dev_mode {
        router_dev_mode(limits, database.readiness, routes, metrics)
    } else {
        router_observed(limits, database.readiness, routes, metrics)
    };
    let app = router.into_make_service_with_connect_info::<SocketAddr>();
    serve_until(
        listener,
        app,
        shutdown_signal(),
        Duration::from_secs(config.shutdown_grace_secs),
    )
    .await?;

    if let Some(task) = metrics_task {
        task.abort();
    }
    tracing::info!("server stopped");
    Ok(())
}

/// The webhook use cases, with the operator's hosts and signing key.
fn webhooks(config: &Config, pool: &db::Pool) -> anyhow::Result<Webhooks> {
    let policy = WebhookPolicy::new(&config.webhook_allowed_hosts, &config.webhook_private_hosts)
        .map_err(anyhow::Error::msg)?;
    Ok(Webhooks::new(
        Arc::new(PgWebhookRepository::new(pool.clone())),
        Arc::new(policy),
        Arc::new(DerivedSecrets::from_config(config)),
        Arc::new(SystemClock),
        Arc::new(TracingAuditLog),
    ))
}

/// Serves until `signal` resolves, then gives in-flight requests `grace` to
/// finish before closing them.
async fn serve_until(
    listener: TcpListener,
    app: IntoMakeServiceWithConnectInfo<Router, SocketAddr>,
    signal: impl Future<Output = ()>,
    grace: Duration,
) -> anyhow::Result<()> {
    let (stop, stopped) = oneshot::channel::<()>();
    let server = axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = stopped.await;
        })
        .into_future();
    let mut server = pin!(server);

    let deadline = async {
        signal.await;
        let _ = stop.send(());
        tokio::time::sleep(grace).await;
    };
    tokio::select! {
        result = &mut server => result.context("server failed")?,
        () = deadline => tracing::warn!(
            grace_secs = grace.as_secs(),
            "requests still running after the grace period; closing them"
        ),
    }
    Ok(())
}

/// Resolves when the process receives Ctrl-C or SIGTERM.
async fn shutdown_signal() {
    let ctrl_c = async {
        if let Err(error) = signal::ctrl_c().await {
            tracing::error!(%error, "cannot listen for Ctrl-C");
            std::future::pending::<()>().await;
        }
    };

    #[cfg(unix)]
    let terminate = async {
        match signal::unix::signal(signal::unix::SignalKind::terminate()) {
            Ok(mut stream) => {
                stream.recv().await;
            }
            Err(error) => {
                tracing::error!(%error, "cannot listen for SIGTERM");
                std::future::pending::<()>().await;
            }
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
    tracing::info!("shutdown signal received, draining");
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use axum::routing::get;
    use tokio::{io::AsyncWriteExt, net::TcpStream};

    use super::*;

    async fn start(
        grace: Duration,
    ) -> anyhow::Result<(
        oneshot::Sender<()>,
        tokio::task::JoinHandle<anyhow::Result<()>>,
        SocketAddr,
    )> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let address = listener.local_addr()?;
        let app = Router::new()
            .route(
                "/stuck",
                get(|| async { tokio::time::sleep(Duration::from_secs(60)).await }),
            )
            .into_make_service_with_connect_info::<SocketAddr>();
        let (signal, signalled) = oneshot::channel::<()>();
        let task = tokio::spawn(serve_until(
            listener,
            app,
            async {
                let _ = signalled.await;
            },
            grace,
        ));
        Ok((signal, task, address))
    }

    #[tokio::test]
    async fn an_idle_server_stops_at_once() -> anyhow::Result<()> {
        let (signal, task, _) = start(Duration::from_secs(30)).await?;
        let started = Instant::now();
        let _ = signal.send(());
        task.await??;
        assert!(started.elapsed() < Duration::from_secs(5));
        Ok(())
    }

    #[tokio::test]
    async fn a_request_that_never_finishes_is_cut_off_after_the_grace_period() -> anyhow::Result<()>
    {
        let (signal, task, address) = start(Duration::from_secs(1)).await?;
        let mut client = TcpStream::connect(address).await?;
        client
            .write_all(b"GET /stuck HTTP/1.1\r\nhost: x\r\n\r\n")
            .await?;
        tokio::time::sleep(Duration::from_millis(200)).await;

        let started = Instant::now();
        let _ = signal.send(());
        tokio::time::timeout(Duration::from_secs(10), task).await???;

        let waited = started.elapsed();
        assert!(
            waited >= Duration::from_millis(900),
            "cut off too early: {waited:?}"
        );
        assert!(waited < Duration::from_secs(5), "not cut off: {waited:?}");
        Ok(())
    }
}
