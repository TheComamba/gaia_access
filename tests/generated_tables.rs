//! Uses the generated tables like another crate does.
//!
//! That the tables match the archive is checked by the workflow that runs the generator every week.

#![cfg(all(feature = "gaiadr3", feature = "gaiadr4"))]

use gaia_access::{
    Column, ColumnSpec, Condition, Contains, Error, Query, Selection, Table, gaiadr3, gaiadr4,
};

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
    fn table_of<C: ColumnSpec>(_: Column<C>) -> &'static str {
        C::Table::NAME
    }
    assert_eq!(table_of(gaiadr3::gaia_source::RA), "gaiadr3.gaia_source");
    assert_eq!(table_of(gaiadr4::gaia_source::RA), "gaiadr4.gaia_source");
}

#[test]
fn types_of_values_follow_from_the_columns() {
    use gaiadr3::{gaia_source as gs, vari_cepheid as vc};

    /// Compiles only if reading the column from a row of this selection gives a value of type `V`.
    fn check<V, S, C: ColumnSpec, I>(_: S, _: Column<C>)
    where
        S: Selection<C::Table> + Contains<C, I, Output<'static> = V>,
    {
    }
    check::<Option<i64>, _, _, _>(gs::SOURCE_ID, gs::SOURCE_ID);
    check::<&str, _, _, _>(gs::DESIGNATION.required(), gs::DESIGNATION);
    let selection = (gs::RA.required(), (gs::TEFF_GSPPHOT, gs::HAS_RVS));
    check::<f64, _, _, _>(selection, gs::RA);
    check::<Option<f32>, _, _, _>(selection, gs::TEFF_GSPPHOT);
    check::<Option<bool>, _, _, _>(selection, gs::HAS_RVS);
    let ampl = vc::FUND_FREQ1_HARMONIC_AMPL_G;
    check::<Option<&[f32]>, _, _, _>(ampl, ampl);
}

#[test]
fn users_can_write_functions_for_any_table() {
    fn near<C: ColumnSpec<Value = f64>>(ra: Column<C>, center: f64) -> Condition<C::Table> {
        ra.between(center - 1.0, center + 1.0)
    }
    fn adql<C: ColumnSpec<Value = f64>>(ra: Column<C>, center: f64) -> Result<String, Error> {
        Query::new().select(ra).filter(near(ra, center)).to_adql()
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
