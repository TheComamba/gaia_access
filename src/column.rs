use std::{fmt, marker::PhantomData};

use crate::{Comparable, Condition, Ordered, Table, Value};

/// A column of the table `T` with values of type `V`.
///
/// In a [selection](crate::Selection), a column yields `Option<V>`, because every column can be null as far as the
/// archive tells. Use [`required`](Column::required) for a plain `V`.
///
/// The methods that compare a column take a value of exactly its type, or a `&str` for text. As in SQL, a row whose
/// value is null fulfils none of these comparisons, not even [`ne`](Column::ne).
///
/// ```
/// # mod gaia_source {
/// #     pub struct Table;
/// #     impl gaia_access::Table for Table {
/// #         const NAME: &'static str = "gaiadr3.gaia_source";
/// #     }
/// #     pub const PHOT_G_MEAN_MAG: gaia_access::Column<Table, f32> = gaia_access::Column::new("phot_g_mean_mag");
/// # }
/// let threshold: f64 = 5.0;
/// gaia_source::PHOT_G_MEAN_MAG.lt(threshold as f32);
/// ```
///
/// The conversion matters for a value exactly at the threshold. `6.7_f32` is slightly smaller than `6.7_f64`, so a star
/// whose magnitude is given as 6.7 would be `< 6.7_f64`. It is not `< 6.7_f32`, and only `6.7_f32` is equal to it.
///
/// A value of another type does not compile:
///
/// ```compile_fail,E0308
/// # mod gaia_source {
/// #     pub struct Table;
/// #     impl gaia_access::Table for Table {
/// #         const NAME: &'static str = "gaiadr3.gaia_source";
/// #     }
/// #     pub const PHOT_G_MEAN_MAG: gaia_access::Column<Table, f32> = gaia_access::Column::new("phot_g_mean_mag");
/// # }
/// let threshold: f64 = 5.0;
/// gaia_source::PHOT_G_MEAN_MAG.lt(threshold);
/// ```
pub struct Column<T, V> {
    name: &'static str,
    /// Uses the type parameters, which exist only for type checking. The `fn() ->` states that a column does not own a
    /// `T` or `V`, so it is `Send` and `Sync` regardless of them.
    marker: PhantomData<fn() -> (T, V)>,
}

impl<T: Table, V: Value> Column<T, V> {
    /// Describes a column by its name as written in ADQL. Names that are reserved words need double quotes, for
    /// example `"\"size\""`.
    ///
    /// The generated modules contain all columns of the archive, so this is only required for other tables.
    pub const fn new(name: &'static str) -> Self {
        Column {
            name,
            marker: PhantomData,
        }
    }

    /// The name of the column as written in ADQL.
    pub const fn name(self) -> &'static str {
        self.name
    }

    /// Selects this column as `V` instead of `Option<V>`. A null is then an error that names the column.
    pub const fn required(self) -> Required<T, V> {
        Required { column: self }
    }

    /// The value is null, that is, missing.
    pub fn is_null(self) -> Condition<T> {
        Condition::new(format!("{} IS NULL", self.name))
    }

    /// The value is not null.
    pub fn is_not_null(self) -> Condition<T> {
        Condition::new(format!("{} IS NOT NULL", self.name))
    }
}

impl<T: Table, V: Comparable> Column<T, V> {
    /// The value is equal to `value`.
    pub fn eq(self, value: V::Operand<'_>) -> Condition<T> {
        self.compare("=", value)
    }

    /// The value is not equal to `value`. Rows without a value are left out.
    pub fn ne(self, value: V::Operand<'_>) -> Condition<T> {
        self.compare("<>", value)
    }

    fn compare(self, operator: &str, value: V::Operand<'_>) -> Condition<T> {
        match V::render(value) {
            Ok(value) => Condition::new(format!("{} {operator} {value}", self.name)),
            Err(message) => self.invalid(message),
        }
    }

    fn invalid(self, message: String) -> Condition<T> {
        Condition::invalid(format!("column {}: {message}", self.name))
    }
}

impl<T: Table, V: Ordered> Column<T, V> {
    /// The value is less than `value`.
    pub fn lt(self, value: V::Operand<'_>) -> Condition<T> {
        self.compare("<", value)
    }

    /// The value is less than or equal to `value`.
    pub fn le(self, value: V::Operand<'_>) -> Condition<T> {
        self.compare("<=", value)
    }

    /// The value is greater than `value`.
    pub fn gt(self, value: V::Operand<'_>) -> Condition<T> {
        self.compare(">", value)
    }

    /// The value is greater than or equal to `value`.
    pub fn ge(self, value: V::Operand<'_>) -> Condition<T> {
        self.compare(">=", value)
    }

    /// The value is between `lower` and `upper`, or equal to one of them.
    pub fn between(self, lower: V::Operand<'_>, upper: V::Operand<'_>) -> Condition<T> {
        match (V::render(lower), V::render(upper)) {
            (Ok(lower), Ok(upper)) => {
                Condition::new(format!("{} BETWEEN {lower} AND {upper}", self.name))
            }
            (Err(message), _) | (_, Err(message)) => self.invalid(message),
        }
    }
}

// Derived implementations would require the same traits of T and V.
impl<T, V> Clone for Column<T, V> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T, V> Copy for Column<T, V> {}

impl<T, V> fmt::Debug for Column<T, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Column").field(&self.name).finish()
    }
}

/// A column that must not be null, created by [`Column::required`].
pub struct Required<T, V> {
    pub(crate) column: Column<T, V>,
}

impl<T, V> Clone for Required<T, V> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T, V> Copy for Required<T, V> {}

impl<T, V> fmt::Debug for Required<T, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Required").field(&self.column.name).finish()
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
        fn check<X: Copy + fmt::Debug + Send + Sync + 'static>(_: X) {}
        // The names and the conversion are const, so that users can declare constants of both kinds.
        const COLUMN: Column<Plain, String> = Column::new("a");
        const REQUIRED: Required<Plain, String> = COLUMN.required();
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
