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

    pub async fn drop(self) -> Result<(), Box<dyn std::error::Error>> {
        let mut admin = AsyncPgConnection::establish(&self.admin_url).await?;
        sql_query(format!("DROP DATABASE {} WITH (FORCE)", self.name))
            .execute(&mut admin)
            .await?;
        Ok(())
    }
}
