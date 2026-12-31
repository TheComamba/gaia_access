//! A small table with a column of every kind, for the tests.

use crate::{Column, Query, Table};

#[derive(Debug)]
pub(crate) struct TestTable;

impl Table for TestTable {
    const NAME: &'static str = "test.table";
}

pub(crate) fn query() -> Query<TestTable> {
    Query::new()
}

pub(crate) const LONG: Column<TestTable, i64> = Column::new("long");
pub(crate) const INT: Column<TestTable, i32> = Column::new("int");
pub(crate) const SHORT: Column<TestTable, i16> = Column::new("short");
pub(crate) const BYTE: Column<TestTable, u8> = Column::new("byte");
pub(crate) const DOUBLE: Column<TestTable, f64> = Column::new("double");
pub(crate) const FLOAT: Column<TestTable, f32> = Column::new("float");
pub(crate) const BOOLEAN: Column<TestTable, bool> = Column::new("boolean");
pub(crate) const TEXT: Column<TestTable, String> = Column::new("text");
pub(crate) const SIZE: Column<TestTable, i32> = Column::new("\"size\"");

pub(crate) const LONGS: Column<TestTable, Vec<i64>> = Column::new("longs");
pub(crate) const INTS: Column<TestTable, Vec<i32>> = Column::new("ints");
pub(crate) const SHORTS: Column<TestTable, Vec<i16>> = Column::new("shorts");
pub(crate) const BYTES: Column<TestTable, Vec<u8>> = Column::new("bytes");
pub(crate) const DOUBLES: Column<TestTable, Vec<f64>> = Column::new("doubles");
pub(crate) const FLOATS: Column<TestTable, Vec<f32>> = Column::new("floats");
pub(crate) const BOOLEANS: Column<TestTable, Vec<bool>> = Column::new("booleans");
pub(crate) const TEXTS: Column<TestTable, Vec<String>> = Column::new("texts");
