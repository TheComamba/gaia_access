//! Uses the generated tables like another crate does.
//!
//! That the tables match the archive is checked by the workflow that runs the generator every week.

#![cfg(all(feature = "gaiadr3", feature = "gaiadr4"))]

use gaia_access::{Column, Condition, Error, Query, Selection, Table, gaiadr3, gaiadr4};

#[test]
fn a_typical_query_is_rendered() {
    use gaiadr3::gaia_source as gs;

    let query = gs::query()
        .select((gs::SOURCE_ID.required(), (gs::RA, gs::DEC), gs::HAS_RVS))
        .filter(gs::PARALLAX.gt(100.0).or(gs::PHOT_G_MEAN_MAG.lt(5.0)))
        .filter(gs::DESIGNATION.ne("Gaia DR3 1"))
        .top(10);
    assert_eq!(
        query.to_adql().unwrap(),
        "SELECT TOP 10 source_id, ra, dec, has_rvs FROM gaiadr3.gaia_source \
         WHERE ((parallax > 100.0) OR (phot_g_mean_mag < 5.0)) AND (designation <> 'Gaia DR3 1')"
    );
}

#[test]
fn the_same_column_belongs_to_the_table_of_its_module() {
    fn table_of<T: Table, V>(_: Column<T, V>) -> &'static str {
        T::NAME
    }
    assert_eq!(table_of(gaiadr3::gaia_source::RA), "gaiadr3.gaia_source");
    assert_eq!(table_of(gaiadr4::gaia_source::RA), "gaiadr4.gaia_source");
}

#[test]
fn row_types_follow_from_the_columns() {
    use gaiadr3::{gaia_source as gs, vari_cepheid as vc};

    /// Compiles only if the selection has this type of row.
    fn check<T: Table, Row>(_: impl Selection<T, Row = Row>) {}
    check::<_, Option<i64>>(gs::SOURCE_ID);
    check::<_, String>(gs::DESIGNATION.required());
    check::<_, (f64, Option<f32>, Option<bool>)>((
        gs::RA.required(),
        gs::TEFF_GSPPHOT,
        gs::HAS_RVS,
    ));
    check::<_, Option<Vec<f32>>>(vc::FUND_FREQ1_HARMONIC_AMPL_G);
}

#[test]
fn users_can_write_functions_for_any_table() {
    fn near<T: Table>(ra: Column<T, f64>, center: f64) -> Condition<T> {
        ra.between(center - 1.0, center + 1.0)
    }
    fn adql<T: Table>(ra: Column<T, f64>, center: f64) -> Result<String, Error> {
        Query::<T>::new()
            .select(ra)
            .filter(near(ra, center))
            .to_adql()
    }
    assert_eq!(
        adql(gaiadr4::gaia_source::RA, 5.0).unwrap(),
        "SELECT ra FROM gaiadr4.gaia_source WHERE (ra BETWEEN 4.0 AND 6.0)"
    );
    assert!(matches!(
        adql(gaiadr3::gaia_source::RA, f64::NAN),
        Err(Error::InvalidQuery(_))
    ));
}
