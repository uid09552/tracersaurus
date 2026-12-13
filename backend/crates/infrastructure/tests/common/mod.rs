//! A disposable database per test, created on the server named by
//! `TRACERSAURUS_TEST_DATABASE_URL` (see `scripts/with-postgres.sh`). A missing
//! variable fails the test; these tests are never skipped.

use std::sync::atomic::{AtomicU32, Ordering};

use diesel::sql_query;
use diesel_async::{AsyncConnection, AsyncPgConnection, RunQueryDsl};

static COUNTER: AtomicU32 = AtomicU32::new(0);

pub struct TestDb {
    admin_url: String,
    pub name: String,
    pub url: String,
}

impl TestDb {
    pub async fn create() -> Result<Self, Box<dyn std::error::Error>> {
        let admin_url = std::env::var("TRACERSAURUS_TEST_DATABASE_URL").map_err(|_| {
            "TRACERSAURUS_TEST_DATABASE_URL is not set; run the tests through \
             scripts/with-postgres.sh (make test does)"
        })?;
        let name = format!(
            "tracersaurus_test_{}_{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let (base, _) = admin_url
            .rsplit_once('/')
            .ok_or("TRACERSAURUS_TEST_DATABASE_URL has no database name")?;
        let mut admin = AsyncPgConnection::establish(&admin_url).await?;
        // The name is generated here, never user input; DDL cannot take bind parameters.
        sql_query(format!("CREATE DATABASE {name}"))
            .execute(&mut admin)
            .await?;
        Ok(Self {
            url: format!("{base}/{name}"),
            admin_url,
            name,
        })
    }

    /// A login role that is a member of `tracersaurus_app`, as the service
    /// would connect, and the URL to use it. Run the migrations first: they
    /// create the group role.
    pub async fn app_url(&self) -> Result<String, Box<dyn std::error::Error>> {
        let role = format!("app_{}", self.name);
        let mut admin = AsyncPgConnection::establish(&self.admin_url).await?;
        sql_query(format!(
            "CREATE ROLE {role} LOGIN PASSWORD 'test' IN ROLE tracersaurus_app"
        ))
        .execute(&mut admin)
        .await?;
        let (_, rest) = self
            .url
            .split_once("://")
            .ok_or("the test database URL has no scheme")?;
        let (_, host_and_db) = rest.rsplit_once('@').unwrap_or(("", rest));
        Ok(format!("postgres://{role}:test@{host_and_db}"))
    }

    /// An owner connection to this database.
    pub async fn owner(&self) -> Result<AsyncPgConnection, Box<dyn std::error::Error>> {
        Ok(AsyncPgConnection::establish(&self.url).await?)
    }

    pub async fn drop(self) -> Result<(), Box<dyn std::error::Error>> {
        let mut admin = AsyncPgConnection::establish(&self.admin_url).await?;
        sql_query(format!("DROP DATABASE {} WITH (FORCE)", self.name))
            .execute(&mut admin)
            .await?;
        for prefix in ["app", "owner"] {
            sql_query(format!("DROP ROLE IF EXISTS {prefix}_{}", self.name))
                .execute(&mut admin)
                .await?;
        }
        Ok(())
    }
}
