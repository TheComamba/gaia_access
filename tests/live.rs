//! Sends queries to the archive itself, which often answers with HTTP status 503 for minutes. Repeat a test that fails
//! with it before looking for a bug.

#![cfg(feature = "gaiadr4")]

use gaia_access::{
    Client, Error, UntypedValue,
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
