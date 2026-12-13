//! `tracersaurus tenant ...`: the CLI adapter for tenant provisioning
//! (ADR 0015). Parses nothing and decides nothing: it calls the use cases.

use std::{sync::Arc, time::Duration};

use anyhow::Context;
use tracersaurus_application::tenants::{Tenants, validate};
use tracersaurus_infrastructure::{
    PgTenantRepository, TracingAuditLog,
    db::{self, DbSettings},
};

use crate::{cli::TenantCommand, config::Config};

/// Who ran the command, for the audit log: the login name, or the Kubernetes
/// service account when run in a Job.
fn operator() -> String {
    ["USER", "LOGNAME", "KUBERNETES_SERVICE_ACCOUNT"]
        .iter()
        .find_map(|key| std::env::var(key).ok().filter(|v| !v.is_empty()))
        .unwrap_or_else(|| "unknown".to_owned())
}

fn tenants(config: &Config) -> anyhow::Result<Tenants> {
    let url = config
        .database_url
        .as_ref()
        .context("database_url is not set; set it in the file or TRACERSAURUS_DATABASE_URL")?;
    let pool = db::pool(&DbSettings {
        url: url.expose().to_owned(),
        pool_size: 1,
        connect_timeout: Duration::from_secs(config.db_connect_timeout_secs),
    })
    .context("cannot set up the database pool")?;
    Ok(Tenants::new(
        Arc::new(PgTenantRepository::new(pool)),
        Arc::new(TracingAuditLog),
    ))
}

pub async fn run(config: &Config, command: TenantCommand) -> anyhow::Result<()> {
    match command {
        TenantCommand::Create { name, display_name } => {
            // Fail on a bad name before anything touches the database.
            validate(&name, display_name.as_deref())?;
            let operator = operator();
            let tenant = tenants(config)?
                .create(&name, display_name.as_deref(), &operator)
                .await?;
            tracing::info!(
                event = "tenant.created",
                name = tenant.name.as_str(),
                id = %tenant.id,
                operator,
                "tenant created"
            );
            println!("{}", tenant.id);
        }
        TenantCommand::List => {
            let list = tenants(config)?
                .list()
                .await
                .map_err(|_| anyhow::anyhow!("the database is not available"))?;
            for tenant in list {
                println!("{}\t{}\t{}", tenant.name, tenant.id, tenant.created_at);
            }
        }
    }
    Ok(())
}
