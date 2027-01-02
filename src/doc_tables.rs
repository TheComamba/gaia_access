// Two tables for the examples in the documentation, which include this file. Unlike the generated tables, they do not
// need a feature.

#[allow(dead_code)]
mod gaia_source {
    use gaia_access::{Column, ColumnSpec, Query};

    pub struct Table;
    impl gaia_access::Table for Table {
        const NAME: &'static str = "gaiadr3.gaia_source";
    }
    pub fn query() -> Query<Table> {
        Query::new()
    }

    pub const SOURCE_ID: Column<SourceId> = Column::new();
    pub enum SourceId {}
    impl ColumnSpec for SourceId {
        type Table = Table;
        type Value = i64;
        const NAME: &'static str = "source_id";
    }

    pub const DESIGNATION: Column<Designation> = Column::new();
    pub enum Designation {}
    impl ColumnSpec for Designation {
        type Table = Table;
        type Value = String;
        const NAME: &'static str = "designation";
    }

    pub const RA: Column<Ra> = Column::new();
    pub enum Ra {}
    impl ColumnSpec for Ra {
        type Table = Table;
        type Value = f64;
        const NAME: &'static str = "ra";
    }

    pub const DEC: Column<Dec> = Column::new();
    pub enum Dec {}
    impl ColumnSpec for Dec {
        type Table = Table;
        type Value = f64;
        const NAME: &'static str = "dec";
    }

    pub const PARALLAX: Column<Parallax> = Column::new();
    pub enum Parallax {}
    impl ColumnSpec for Parallax {
        type Table = Table;
        type Value = f64;
        const NAME: &'static str = "parallax";
    }

    pub const PHOT_G_MEAN_MAG: Column<PhotGMeanMag> = Column::new();
    pub enum PhotGMeanMag {}
    impl ColumnSpec for PhotGMeanMag {
        type Table = Table;
        type Value = f32;
        const NAME: &'static str = "phot_g_mean_mag";
    }

    pub const TEFF_GSPPHOT: Column<TeffGspphot> = Column::new();
    pub enum TeffGspphot {}
    impl ColumnSpec for TeffGspphot {
        type Table = Table;
        type Value = f32;
        const NAME: &'static str = "teff_gspphot";
    }

    pub const HAS_RVS: Column<HasRvs> = Column::new();
    pub enum HasRvs {}
    impl ColumnSpec for HasRvs {
        type Table = Table;
        type Value = bool;
        const NAME: &'static str = "has_rvs";
    }
}

#[allow(dead_code)]
mod ap_class {
    pub struct Table;
    impl gaia_access::Table for Table {
        const NAME: &'static str = "gaiadr4.ap_class";
    }
    pub fn query() -> gaia_access::Query<Table> {
        gaia_access::Query::new()
    }
}
