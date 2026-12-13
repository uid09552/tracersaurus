//! A disposable database per test (`TRACERSAURUS_TEST_DATABASE_URL`).

use std::{
    error::Error,
    sync::atomic::{AtomicU32, Ordering},
};

use diesel::sql_query;
use diesel_async::{AsyncConnection, AsyncPgConnection, RunQueryDsl};

pub type TestResult = Result<(), Box<dyn Error>>;

static COUNTER: AtomicU32 = AtomicU32::new(0);

pub struct TestDb {
    admin_url: String,
    name: String,
    pub url: String,
}

impl TestDb {
    pub async fn create() -> Result<Self, Box<dyn Error>> {
        let admin_url = std::env::var("TRACERSAURUS_TEST_DATABASE_URL").map_err(|_| {
            "TRACERSAURUS_TEST_DATABASE_URL is not set; run the tests through \
             scripts/with-postgres.sh (make test does)"
        })?;
        let name = format!(
            "tracersaurus_dev_{}_{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let (base, _) = admin_url
            .rsplit_once('/')
            .ok_or("TRACERSAURUS_TEST_DATABASE_URL has no database name")?;
        let mut admin = AsyncPgConnection::establish(&admin_url).await?;
        // The name is generated here; DDL cannot take bind parameters.
        sql_query(format!("CREATE DATABASE {name}"))
            .execute(&mut admin)
            .await?;
        Ok(Self {
            url: format!("{base}/{name}"),
            admin_url,
            name,
        })
    }

    pub async fn drop(self) -> TestResult {
        let mut admin = AsyncPgConnection::establish(&self.admin_url).await?;
        sql_query(format!("DROP DATABASE {} WITH (FORCE)", self.name))
            .execute(&mut admin)
            .await?;
        Ok(())
    }
}
