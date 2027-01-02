//! A small table with a column of every kind, for the tests.

use crate::{Column, ColumnSpec, Contains, Query, Row, Table};

#[derive(Debug)]
pub(crate) struct TestTable;

impl Table for TestTable {
    const NAME: &'static str = "test.table";
}

pub(crate) fn query() -> Query<TestTable> {
    Query::new()
}

/// The values of a column in all rows.
pub(crate) fn values<S, C: ColumnSpec, I>(rows: &[Row<S>], column: Column<C>) -> Vec<S::Output<'_>>
where
    S: Contains<C, I>,
{
    rows.iter().map(|row| row.get(column)).collect()
}

macro_rules! columns {
    ($($constant:ident $name:ident $value:ty, $adql:literal;)*) => {$(
        pub(crate) enum $name {}

        impl ColumnSpec for $name {
            type Table = TestTable;
            type Value = $value;
            const NAME: &'static str = $adql;
        }

        pub(crate) const $constant: Column<$name> = Column::new();
    )*};
}

columns! {
    LONG Long i64, "long";
    INT Int i32, "int";
    SHORT Short i16, "short";
    BYTE Byte u8, "byte";
    DOUBLE Double f64, "double";
    FLOAT Float f32, "float";
    BOOLEAN Boolean bool, "boolean";
    TEXT Text String, "text";
    SIZE Size i32, "\"size\"";
    LONGS Longs Vec<i64>, "longs";
    INTS Ints Vec<i32>, "ints";
    SHORTS Shorts Vec<i16>, "shorts";
    BYTES Bytes Vec<u8>, "bytes";
    DOUBLES Doubles Vec<f64>, "doubles";
    FLOATS Floats Vec<f32>, "floats";
    BOOLEANS Booleans Vec<bool>, "booleans";
    TEXTS Texts Vec<String>, "texts";
}
