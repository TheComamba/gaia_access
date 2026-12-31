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
