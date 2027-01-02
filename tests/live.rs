//! Sends queries to the archive itself. It often answers with HTTP status 503 for minutes, so requests are repeated. If a
//! test fails with it all the same, run it again before looking for a bug.

#![cfg(feature = "gaiadr4")]

use std::time::Duration;

use gaia_access::{
    Client, Column, ColumnSpec, Condition, Error, Query, Table, UntypedValue,
    gaiadr4::{gaia_source as gs, nss_multiplicity as nm},
};

fn client() -> Client {
    Client::new().retry(10, Duration::from_secs(20))
}

#[test]
#[ignore = "needs the archive"]
fn columns_of_every_kind_are_read() {
    let query = gs::query()
        .select((
            (gs::DESIGNATION.required(), gs::SOURCE_ID.required()),
            (gs::RA.required(), gs::PHOT_G_MEAN_MAG.required()),
            gs::HAS_SYSTEMIC_RV.required(),
        ))
        .filter(gs::PHOT_G_MEAN_MAG.lt(5.0))
        .filter(gs::HAS_SYSTEMIC_RV.eq(true))
        .top(3);
    let rows = client().fetch(&query).unwrap();

    assert_eq!(rows.len(), 3);
    for row in rows {
        let (ra, magnitude) = (row.get(gs::RA), row.get(gs::PHOT_G_MEAN_MAG));
        // Only matches if the number is exact.
        let source_id = row.get(gs::SOURCE_ID);
        assert_eq!(row.get(gs::DESIGNATION), format!("Gaia DR4 {source_id}"));
        assert!((0.0..360.0).contains(&ra), "{ra}");
        assert!(magnitude < 5.0, "{magnitude}");
        assert!(row.get(gs::HAS_SYSTEMIC_RV));
    }
}

#[test]
#[ignore = "needs the archive"]
fn arrays_are_read_with_and_without_types() {
    let query = nm::query()
        .select((nm::SOURCE_ID.required(), nm::RELATED_SOURCES.required()))
        .filter(nm::NUMBER_OF_PAIRS.eq(1))
        .top(1);
    let row = client().fetch(&query).unwrap().remove(0);
    let (source_id, related_sources) = (row.get(nm::SOURCE_ID), row.get(nm::RELATED_SOURCES));
    assert_eq!(related_sources.len(), 1);

    let result = client()
        .fetch_adql(&format!(
            "SELECT related_sources, 'é+&%=' AS text FROM gaiadr4.nss_multiplicity WHERE source_id = {source_id}"
        ))
        .unwrap();
    assert_eq!(result.columns, ["related_sources", "text"]);
    let related_sources = related_sources.iter().copied().map(UntypedValue::Integer);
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
    match client().fetch_adql(adql) {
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
    enum TableName {}
    impl ColumnSpec for TableName {
        type Table = Columns;
        type Value = String;
        const NAME: &'static str = "table_name";
    }
    enum ColumnName {}
    impl ColumnSpec for ColumnName {
        type Table = Columns;
        type Value = String;
        const NAME: &'static str = "column_name";
    }
    enum Size {}
    impl ColumnSpec for Size {
        type Table = Columns;
        type Value = i32;
        const NAME: &'static str = "\"size\"";
    }
    const TABLE_NAME: Column<TableName> = Column::new();
    const COLUMN_NAME: Column<ColumnName> = Column::new();
    const SIZE: Column<Size> = Column::new();

    // The sizes repeat up to 50 times, and most of this table have none.
    let condition: Condition<Columns> =
        SIZE.is_not_null().or(TABLE_NAME.eq("gaiadr3.vari_cepheid"));
    let query = Query::new()
        .select((TABLE_NAME.required(), COLUMN_NAME.required(), SIZE))
        .filter(condition);
    let client = client();
    let mut count = 0;
    let mut found = Vec::new();
    for batch in client.fetch_batched(&query, SIZE).batch_size(90) {
        count += 1;
        found.extend(batch.unwrap());
    }
    assert!(count > 3, "{count}");
    assert!(found.iter().any(|row| row.get(SIZE).is_none()));
    let expected = client.fetch(&query).unwrap();
    assert_eq!(client.count(&query).unwrap(), found.len() as u64);
    let [found, expected] = [&found, &expected].map(|rows| {
        let values = rows
            .iter()
            .map(|row| (row.get(TABLE_NAME), row.get(COLUMN_NAME), row.get(SIZE)));
        let mut values: Vec<_> = values.collect();
        values.sort();
        values
    });
    assert_eq!(found, expected);
}
