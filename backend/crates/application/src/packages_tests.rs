use std::{collections::HashMap, future::Future, pin::Pin, sync::Arc, sync::Mutex};

use tracersaurus_domain::{PackageIdentity, TenantId};

use crate::packages::{PackageError, PackageRecord, PackageRepository, Packages};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// One row per (tenant, key), like the table.
#[derive(Default)]
struct Rows(Mutex<HashMap<(String, String), String>>);

impl PackageRepository for Rows {
    fn find_or_create<'a>(
        &'a self,
        tenant: &'a TenantId,
        identity: &'a PackageIdentity,
    ) -> Fut<'a, Result<PackageRecord, PackageError>> {
        Box::pin(async move {
            let mut rows = self.0.lock().map_err(|_| PackageError::Unavailable)?;
            let next = rows.len() + 1;
            let id = rows
                .entry((tenant.as_str().to_owned(), identity.key.clone()))
                .or_insert_with(|| format!("pk-{next}"))
                .clone();
            Ok(PackageRecord {
                id,
                identity: identity.clone(),
            })
        })
    }
}

fn tenant(id: &str) -> Result<TenantId, Box<dyn std::error::Error>> {
    Ok(TenantId::new(id)?)
}

const ACME: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const GLOBEX: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";

#[tokio::test]
async fn purls_that_differ_only_in_qualifiers_are_one_package()
-> Result<(), Box<dyn std::error::Error>> {
    let packages = Packages::new(Arc::new(Rows::default()));
    let acme = tenant(ACME)?;
    let a = packages
        .register(
            &acme,
            Some("pkg:npm/lodash@4.17.21?package-id=abc"),
            "library",
            "lodash",
            "4.17.21",
        )
        .await?;
    let b = packages
        .register(
            &acme,
            Some("pkg:npm/lodash@4.17.21"),
            "library",
            "lodash",
            "4.17.21",
        )
        .await?;
    assert_eq!(a.id, b.id);
    assert_eq!(a.identity.key, "pkg:npm/lodash@4.17.21");
    Ok(())
}

#[tokio::test]
async fn the_same_purl_in_two_tenants_is_two_packages() -> Result<(), Box<dyn std::error::Error>> {
    let packages = Packages::new(Arc::new(Rows::default()));
    let a = packages
        .register(
            &tenant(ACME)?,
            Some("pkg:npm/lodash@4.17.21"),
            "library",
            "lodash",
            "4.17.21",
        )
        .await?;
    let b = packages
        .register(
            &tenant(GLOBEX)?,
            Some("pkg:npm/lodash@4.17.21"),
            "library",
            "lodash",
            "4.17.21",
        )
        .await?;
    assert_ne!(a.id, b.id);
    Ok(())
}

#[tokio::test]
async fn a_component_without_a_usable_purl_is_keyed_by_type_name_and_version()
-> Result<(), Box<dyn std::error::Error>> {
    let packages = Packages::new(Arc::new(Rows::default()));
    let acme = tenant(ACME)?;
    let none = packages
        .register(&acme, None, "library", "left-pad", "1.3.0")
        .await?;
    assert_eq!(none.identity.key, "nopurl:library/left-pad@1.3.0");
    assert!(none.identity.purl_missing);
    let rejected = packages
        .register(
            &acme,
            Some("pkg:pypi/team/requests@2.31.0"),
            "library",
            "left-pad",
            "1.3.0",
        )
        .await?;
    assert_eq!(
        rejected.id, none.id,
        "the rejected purl falls back to the same key"
    );
    Ok(())
}
