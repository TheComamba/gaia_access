//! Sends queries to the archive itself, which often answers with HTTP status 503 for minutes. Repeat a test that fails
//! with it before looking for a bug.

#![cfg(feature = "gaiadr4")]

use std::{thread::sleep, time::Duration};

use gaia_access::{
    Client, Column, Condition, Error, Query, Table, UntypedValue,
    gaiadr4::{gaia_source as gs, nss_multiplicity as nm},
};

#[test]
#[ignore = "needs the archive"]
fn columns_of_every_kind_are_read() {
    let rows = gs::query()
        .select((
            (gs::DESIGNATION.required(), gs::SOURCE_ID.required()),
            (gs::RA.required(), gs::PHOT_G_MEAN_MAG.required()),
            gs::HAS_SYSTEMIC_RV.required(),
        ))
        .filter(gs::PHOT_G_MEAN_MAG.lt(5.0))
        .filter(gs::HAS_SYSTEMIC_RV.eq(true))
        .top(3)
        .fetch()
        .unwrap();

    assert_eq!(rows.len(), 3);
    for ((designation, source_id), (ra, magnitude), has_systemic_rv) in rows {
        // Only matches if the number is exact.
        assert_eq!(designation, format!("Gaia DR4 {source_id}"));
        assert!((0.0..360.0).contains(&ra), "{ra}");
        assert!(magnitude < 5.0, "{magnitude}");
        assert!(has_systemic_rv);
    }
}

#[test]
#[ignore = "needs the archive"]
fn arrays_are_read_with_and_without_types() {
    let (source_id, related_sources) = nm::query()
        .select((nm::SOURCE_ID.required(), nm::RELATED_SOURCES.required()))
        .filter(nm::NUMBER_OF_PAIRS.eq(1))
        .top(1)
        .fetch()
        .unwrap()
        .remove(0);
    assert_eq!(related_sources.len(), 1);

    let result = Client::new()
        .fetch_adql(&format!(
            "SELECT related_sources, 'é+&%=' AS text FROM gaiadr4.nss_multiplicity WHERE source_id = {source_id}"
        ))
        .unwrap();
    assert_eq!(result.columns, ["related_sources", "text"]);
    let related_sources = related_sources.into_iter().map(UntypedValue::Integer);
    assert_eq!(
        result.rows,
        [[
            UntypedValue::Array(related_sources.collect()),
            UntypedValue::Text("é+&%=".to_string())
        ]]
    );
}

#[test]
#[ignore = "needs the archive"]
fn a_rejected_query_is_explained() {
    let adql = "SELECT nonsense FROM gaiadr4.gaia_source";
    match Client::new().fetch_adql(adql) {
        Err(Error::Service {
            status: 400,
            message,
        }) => assert!(
            message.contains(r#"Unknown column "nonsense""#),
            "{message}"
        ),
        other => panic!("{other:?}"),
    }
}

#[test]
#[ignore = "needs the archive"]
fn the_archive_returns_the_same_rows_in_batches_as_at_once() {
    struct Columns;
    impl Table for Columns {
        const NAME: &'static str = "tap_schema.columns";
    }
    const TABLE_NAME: Column<Columns, String> = Column::new("table_name");
    const COLUMN_NAME: Column<Columns, String> = Column::new("column_name");
    const SIZE: Column<Columns, i32> = Column::new("\"size\"");

    // The sizes repeat up to 50 times, and most of this table have none.
    let condition: Condition<Columns> =
        SIZE.is_not_null().or(TABLE_NAME.eq("gaiadr3.vari_cepheid"));
    let query = Query::new()
        .select((TABLE_NAME.required(), COLUMN_NAME.required(), SIZE))
        .filter(condition);
    let batches = query.fetch_batched(SIZE).batch_size(90);
    let (mut count, mut failures) = (0, 0);
    let mut found = Vec::new();
    for batch in batches {
        match batch {
            Ok(rows) => {
                count += 1;
                found.extend(rows);
            }
            Err(Error::Service { status: 503, .. }) if failures < 10 => {
                failures += 1;
                sleep(Duration::from_secs(20));
            }
            Err(error) => panic!("{error}"),
        }
    }
    assert!(count > 3, "{count}");
    assert!(found.iter().any(|(_, _, size)| size.is_none()));
    let mut expected = query.fetch().unwrap();
    found.sort();
    expected.sort();
    assert_eq!(found, expected);
}
