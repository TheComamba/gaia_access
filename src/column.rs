use std::{fmt, marker::PhantomData};

use crate::{Comparable, Condition, Ordered, Row, Table, Value};

/// What identifies a column: its table, its type and its name.
///
/// Every column has a type of its own that implements this trait, so that the compiler can tell columns apart. This
/// crate does so for every generated column: `gaia_source::RA` is a `Column<gaia_source::Ra>`. Implement it yourself
/// for the columns of a [table](Table) that the crate does not know.
pub trait ColumnSpec {
    /// The table that contains the column.
    type Table: Table;

    /// The type of the values.
    type Value: Value;

    /// The name of the column as written in ADQL. Names that are reserved words need double quotes, for example
    /// `"\"size\""`.
    const NAME: &'static str;
}

/// The column that `C` identifies. `V` stands for the type of its values, [`ColumnSpec::Value`].
///
/// A [row](crate::Row) has an `Option<V>` for a column, because every column can be null as far as the archive tells.
/// Use [`required`](Column::required) for a plain `V`.
///
/// The methods that compare a column take a value of exactly its type, or a `&str` for text. As in SQL, a row whose
/// value is null fulfils none of these comparisons, not even [`ne`](Column::ne).
///
/// ```
/// # include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/doc_tables.rs"));
/// # fn main() {
/// let threshold: f64 = 5.0;
/// gaia_source::PHOT_G_MEAN_MAG.lt(threshold as f32);
/// # }
/// ```
///
/// The conversion matters for a value exactly at the threshold. `6.7_f32` is slightly smaller than `6.7_f64`, so a star
/// whose magnitude is given as 6.7 would be `< 6.7_f64`. It is not `< 6.7_f32`, and only `6.7_f32` is equal to it.
///
/// A value of another type does not compile:
///
/// ```compile_fail,E0308
/// # include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/doc_tables.rs"));
/// # fn main() {
/// let threshold: f64 = 5.0;
/// gaia_source::PHOT_G_MEAN_MAG.lt(threshold);
/// # }
/// ```
pub struct Column<C> {
    /// Uses the type parameter, which exists only for type checking. The `fn() ->` states that a column does not own a
    /// `C`, so it is `Send` and `Sync` regardless of it.
    marker: PhantomData<fn() -> C>,
}

impl<C: ColumnSpec> Column<C> {
    /// The column that `C` identifies. The generated modules contain all columns of the archive as constants.
    pub const fn new() -> Self {
        Column {
            marker: PhantomData,
        }
    }

    /// The name of the column as written in ADQL.
    pub const fn name(self) -> &'static str {
        C::NAME
    }

    /// Selects this column as `V` instead of `Option<V>`. A null is then an error that names the column.
    pub const fn required(self) -> Required<C> {
        Required {
            marker: PhantomData,
        }
    }

    /// A row that consists of this column with the given value, or null. It takes what [`Row::get`] returns.
    ///
    /// This is for [tests without the archive](Row#testing-without-the-archive).
    pub fn with(self, value: Option<<C::Value as Value>::Borrowed<'_>>) -> Row<Self> {
        Row::new(value.map(C::Value::from_borrowed))
    }

    /// The value is null, that is, missing.
    pub fn is_null(self) -> Condition<C::Table> {
        Condition::new(format!("{} IS NULL", C::NAME))
    }

    /// The value is not null.
    pub fn is_not_null(self) -> Condition<C::Table> {
        Condition::new(format!("{} IS NOT NULL", C::NAME))
    }
}

impl<C: ColumnSpec<Value: Comparable>> Column<C> {
    /// The value is equal to `value`.
    pub fn eq(self, value: <C::Value as Comparable>::Operand<'_>) -> Condition<C::Table> {
        self.compare("=", value)
    }

    /// The value is not equal to `value`. Rows without a value are left out.
    pub fn ne(self, value: <C::Value as Comparable>::Operand<'_>) -> Condition<C::Table> {
        self.compare("<>", value)
    }

    fn compare(
        self,
        operator: &str,
        value: <C::Value as Comparable>::Operand<'_>,
    ) -> Condition<C::Table> {
        match C::Value::render(value) {
            Ok(value) => Condition::new(format!("{} {operator} {value}", C::NAME)),
            Err(message) => self.invalid(message),
        }
    }

    fn invalid(self, message: String) -> Condition<C::Table> {
        Condition::invalid(format!("column {}: {message}", C::NAME))
    }
}

impl<C: ColumnSpec<Value: Ordered>> Column<C> {
    /// The value is less than `value`.
    pub fn lt(self, value: <C::Value as Comparable>::Operand<'_>) -> Condition<C::Table> {
        self.compare("<", value)
    }

    /// The value is less than or equal to `value`.
    pub fn le(self, value: <C::Value as Comparable>::Operand<'_>) -> Condition<C::Table> {
        self.compare("<=", value)
    }

    /// The value is greater than `value`.
    pub fn gt(self, value: <C::Value as Comparable>::Operand<'_>) -> Condition<C::Table> {
        self.compare(">", value)
    }

    /// The value is greater than or equal to `value`.
    pub fn ge(self, value: <C::Value as Comparable>::Operand<'_>) -> Condition<C::Table> {
        self.compare(">=", value)
    }

    /// The value is between `lower` and `upper`, or equal to one of them.
    pub fn between(
        self,
        lower: <C::Value as Comparable>::Operand<'_>,
        upper: <C::Value as Comparable>::Operand<'_>,
    ) -> Condition<C::Table> {
        match (C::Value::render(lower), C::Value::render(upper)) {
            (Ok(lower), Ok(upper)) => {
                Condition::new(format!("{} BETWEEN {lower} AND {upper}", C::NAME))
            }
            (Err(message), _) | (_, Err(message)) => self.invalid(message),
        }
    }
}

impl<C: ColumnSpec> Default for Column<C> {
    fn default() -> Self {
        Self::new()
    }
}

// Derived implementations would require the same traits of C.
impl<C> Clone for Column<C> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<C> Copy for Column<C> {}

impl<C: ColumnSpec> fmt::Debug for Column<C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Column").field(&C::NAME).finish()
    }
}

/// A column that must not be null, created by [`Column::required`].
pub struct Required<C> {
    /// See the marker of [`Column`].
    marker: PhantomData<fn() -> C>,
}

impl<C: ColumnSpec> Required<C> {
    /// A row that consists of this column with the given value. It takes what [`Row::get`] returns.
    ///
    /// This is for [tests without the archive](Row#testing-without-the-archive).
    pub fn with(self, value: <C::Value as Value>::Borrowed<'_>) -> Row<Self> {
        Row::new(C::Value::from_borrowed(value))
    }
}

impl<C> Clone for Required<C> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<C> Copy for Required<C> {}

impl<C: ColumnSpec> fmt::Debug for Required<C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Required").field(&C::NAME).finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_table::*;

    #[track_caller]
    fn assert_adql(condition: Condition<TestTable>, expected: &str) {
        let mut adql = String::new();
        condition.render(&mut adql).unwrap();
        assert_eq!(adql, expected);
    }

    #[track_caller]
    fn assert_invalid(condition: Condition<TestTable>, expected: &str) {
        assert_eq!(condition.render(&mut String::new()).unwrap_err(), expected);
    }

    #[test]
    fn text_can_be_compared_by_size() {
        assert_adql(TEXT.ne("b"), "(text <> 'b')");
        assert_adql(TEXT.lt("b"), "(text < 'b')");
        assert_adql(TEXT.le("b"), "(text <= 'b')");
        assert_adql(TEXT.gt("b"), "(text > 'b')");
        assert_adql(TEXT.ge("b"), "(text >= 'b')");
        assert_adql(TEXT.between("a'", "b"), "(text BETWEEN 'a''' AND 'b')");
    }

    #[test]
    fn text_does_not_have_to_be_static() {
        let name = String::from("Gaia DR3 1");
        let condition = TEXT.eq(&name);
        drop(name);
        assert_adql(condition, "(text = 'Gaia DR3 1')");
    }

    #[test]
    fn reserved_names_keep_their_quotes() {
        assert_eq!(SIZE.name(), "\"size\"");
        assert_adql(SIZE.eq(1), "(\"size\" = 1)");
        assert_adql(SIZE.between(1, 2), "(\"size\" BETWEEN 1 AND 2)");
        assert_adql(SIZE.is_null(), "(\"size\" IS NULL)");
    }

    #[test]
    fn every_kind_of_column_can_be_checked_for_null() {
        assert_adql(BOOLEAN.is_null(), "(boolean IS NULL)");
        assert_adql(TEXTS.is_not_null(), "(texts IS NOT NULL)");
    }

    #[test]
    fn between_needs_two_finite_limits() {
        assert_adql(DOUBLE.between(-1.0, 1.0), "(double BETWEEN -1.0 AND 1.0)");
        let message = "column float: inf cannot be compared with";
        assert_invalid(FLOAT.between(f32::INFINITY, 1.0), message);
        assert_invalid(FLOAT.between(1.0, f32::INFINITY), message);
        assert_invalid(FLOAT.between(f32::INFINITY, f32::NAN), message);
    }

    #[test]
    fn columns_do_not_need_anything_from_their_table() {
        /// Neither `Send`, `Sync`, `Clone` nor `Debug`.
        struct Plain(#[allow(dead_code)] *const u8);
        impl Table for Plain {
            const NAME: &'static str = "plain";
        }
        struct PlainColumn(#[allow(dead_code)] *const u8);
        impl ColumnSpec for PlainColumn {
            type Table = Plain;
            type Value = String;
            const NAME: &'static str = "a";
        }
        fn check<X: Copy + fmt::Debug + Send + Sync + 'static>(_: X) {}
        // The names and the conversion are const, so that users can declare constants of both kinds.
        const COLUMN: Column<PlainColumn> = Column::new();
        const REQUIRED: Required<PlainColumn> = COLUMN.required();
        const NAME: &str = COLUMN.name();
        check(COLUMN);
        check(REQUIRED);
        assert_eq!(NAME, "a");

        fn check_condition<X: Clone + fmt::Debug + Send + Sync + 'static>(_: X) {}
        check_condition(COLUMN.is_null());
        check_condition(crate::Query::<Plain>::new().select(COLUMN));
    }

    #[test]
    fn debug_shows_the_name() {
        assert_eq!(format!("{LONG:?}"), "Column(\"long\")");
        assert_eq!(format!("{:?}", LONG.required()), "Required(\"long\")");
    }
}
