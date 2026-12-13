//! Timestamps as microseconds since the epoch. Diesel (without its optional
//! date crates) has no writer for `SystemTime`, so values go in as a number of
//! microseconds that Postgres turns into a `timestamptz` exactly, and come out
//! the same way (`extract(epoch from x) * 1000000`).

use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub(crate) fn from_micros(micros: i64) -> SystemTime {
    match u64::try_from(micros) {
        Ok(m) => UNIX_EPOCH + Duration::from_micros(m),
        Err(_) => UNIX_EPOCH - Duration::from_micros(micros.unsigned_abs()),
    }
}

pub(crate) fn micros(at: SystemTime) -> i64 {
    match at.duration_since(UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_micros()).unwrap_or(i64::MAX),
        Err(e) => -i64::try_from(e.duration().as_micros()).unwrap_or(i64::MAX),
    }
}

/// A `timestamptz` expression for a `SystemTime`.
macro_rules! ts {
    ($at:expr) => {
        diesel::dsl::sql::<diesel::sql_types::Timestamptz>("TIMESTAMPTZ 'epoch' + ")
            .bind::<diesel::sql_types::BigInt, _>($crate::sqltime::micros($at))
            .sql(" * INTERVAL '1 microsecond'")
    };
}

/// The same for a nullable column.
macro_rules! ts_opt {
    ($at:expr) => {
        diesel::dsl::sql::<diesel::sql_types::Nullable<diesel::sql_types::Timestamptz>>(
            "TIMESTAMPTZ 'epoch' + ",
        )
        .bind::<diesel::sql_types::BigInt, _>($crate::sqltime::micros($at))
        .sql(" * INTERVAL '1 microsecond'")
    };
}

pub(crate) use {ts, ts_opt};
