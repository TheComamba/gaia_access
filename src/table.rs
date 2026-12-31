/// A table of the archive.
///
/// This crate implements the trait for the marker type of every generated table. Implement it yourself to query a
/// table that the crate does not know:
///
/// ```
/// use gaia_access::{Column, Query, Table};
///
/// struct MyTable;
///
/// impl Table for MyTable {
///     const NAME: &'static str = "my_schema.my_table";
/// }
///
/// const RA: Column<MyTable, f64> = Column::new("ra");
///
/// let query = Query::<MyTable>::new().select(RA);
/// assert_eq!(query.to_adql()?, "SELECT ra FROM my_schema.my_table");
/// # Ok::<(), gaia_access::Error>(())
/// ```
pub trait Table {
    /// The full name of the table as written in ADQL, for example `gaiadr3.gaia_source`.
    const NAME: &'static str;
}
