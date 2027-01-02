use std::fmt;

use crate::{Column, ColumnSpec, Required, Value, selection::sealed};

/// A row of a result with the [selection](crate::Selection) `S`.
///
/// Its values are read by their columns, so the order of the selection does not matter:
///
/// ```no_run
/// # include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/doc_tables.rs"));
/// # fn main() -> Result<(), gaia_access::Error> {
/// use gaia_source as gs;
///
/// struct Star {
///     ra: f64,
///     dec: f64,
///     temperature: Option<f32>,
/// }
///
/// let query = gs::query()
///     .select((gs::RA.required(), gs::DEC.required(), gs::TEFF_GSPPHOT))
///     .top(3);
/// let stars: Vec<Star> = query
///     .fetch()?
///     .iter()
///     .map(|row| Star {
///         ra: row.get(gs::RA),
///         dec: row.get(gs::DEC),
///         temperature: row.get(gs::TEFF_GSPPHOT),
///     })
///     .collect();
/// # Ok(())
/// # }
/// ```
///
/// # The type of a row
///
/// A function that takes a row needs the type of the selection. It consists of the types that identify the columns,
/// which have the names of the constants in camel case:
///
/// ```
/// # include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/doc_tables.rs"));
/// # fn main() {
/// use gaia_access::{Column, Query, Required, Row};
/// use gaia_source as gs;
///
/// type Star = (Required<gs::Designation>, Column<gs::TeffGspphot>);
///
/// fn bright_stars() -> Query<gs::Table, Star> {
///     gs::query()
///         .select((gs::DESIGNATION.required(), gs::TEFF_GSPPHOT))
///         .filter(gs::PHOT_G_MEAN_MAG.lt(5.0))
/// }
///
/// fn describe(star: &Row<Star>) -> String {
///     match star.get(gs::TEFF_GSPPHOT) {
///         Some(temperature) => format!("{}: {temperature} K", star.get(gs::DESIGNATION)),
///         None => star.get(gs::DESIGNATION).to_string(),
///     }
/// }
/// # }
/// ```
///
/// # Testing without the archive
///
/// Code that takes rows can be tested with rows of invented values. `with` gives a column a value, and a tuple of rows
/// converts into a row of the tuple:
///
/// ```
/// # include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/doc_tables.rs"));
/// # fn main() {
/// use gaia_access::{Column, Required, Row};
/// use gaia_source as gs;
///
/// type Star = (Required<gs::Designation>, Column<gs::TeffGspphot>);
///
/// fn is_hot(star: &Row<Star>) -> bool {
///     star.get(gs::TEFF_GSPPHOT).is_some_and(|temperature| temperature > 10_000.0)
/// }
///
/// let star = Row::from((
///     gs::DESIGNATION.required().with("Gaia DR3 1"),
///     gs::TEFF_GSPPHOT.with(Some(12_000.0)),
/// ));
/// assert!(is_hot(&star));
/// # }
/// ```
///
/// The columns must be in the same order as in the type of the row, and nested in the same way, with a `Row::from` for
/// each inner tuple. Otherwise, it does not compile:
///
/// ```compile_fail,E0308
/// # include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/doc_tables.rs"));
/// # fn main() {
/// # use gaia_access::{Required, Row};
/// # use gaia_source as gs;
/// fn position(star: &Row<(Required<gs::Ra>, Required<gs::Dec>)>) {}
///
/// let star = Row::from((gs::DEC.required().with(2.0), gs::RA.required().with(1.0)));
/// position(&star);
/// # }
/// ```
pub struct Row<S: sealed::Selection> {
    pub(crate) values: S::Values,
}

impl<S: sealed::Selection> Row<S> {
    pub(crate) fn new(values: S::Values) -> Self {
        Row { values }
    }

    /// The value of a column: an `Option`, unless it was selected as [`required`](Column::required).
    ///
    /// Numbers and booleans are returned as they are. Text and arrays stay in the row, which lends them as `&str` and as
    /// a slice. Use `to_string` or `to_vec` to keep them longer than the row.
    ///
    /// A column that was not selected does not compile:
    ///
    /// ```compile_fail,E0277
    /// # include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/doc_tables.rs"));
    /// # fn main() -> Result<(), gaia_access::Error> {
    /// # use gaia_source as gs;
    /// for row in gs::query().select((gs::RA, gs::DEC)).top(3).fetch()? {
    ///     row.get(gs::TEFF_GSPPHOT);
    /// }
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// Neither does a column that was selected twice, because it is not clear which of them to read:
    ///
    /// ```compile_fail,E0284
    /// # include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/doc_tables.rs"));
    /// # fn main() -> Result<(), gaia_access::Error> {
    /// # use gaia_source as gs;
    /// for row in gs::query().select((gs::RA, gs::RA.required())).top(3).fetch()? {
    ///     row.get(gs::RA);
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub fn get<C: ColumnSpec, I>(&self, _column: Column<C>) -> S::Output<'_>
    where
        S: Contains<C, I>,
    {
        S::get(&self.values)
    }
}

// Derived implementations would require the same traits of S.
impl<S: sealed::Selection> Clone for Row<S> {
    fn clone(&self) -> Self {
        Row {
            values: self.values.clone(),
        }
    }
}

impl<S: sealed::Selection> fmt::Debug for Row<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut row = f.debug_struct("Row");
        S::debug(&self.values, &mut row);
        row.finish()
    }
}

/// A [selection](crate::Selection) that contains the column `C`, exactly once.
///
/// Only functions that are generic over selections have to mention this trait. The compiler infers `I`, the position of
/// the column:
///
/// ```
/// # include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/doc_tables.rs"));
/// # fn main() {
/// use gaia_access::{Contains, Row, Selection};
/// use gaia_source as gs;
///
/// /// Takes any row with a right ascension that is required.
/// fn hours<S, I>(row: &Row<S>) -> f64
/// where
///     S: Selection<gs::Table> + for<'a> Contains<gs::Ra, I, Output<'a> = f64>,
/// {
///     row.get(gs::RA) / 15.0
/// }
/// # }
/// ```
#[diagnostic::on_unimplemented(
    message = "the column `{C}` is not part of the selection `{Self}`",
    label = "this column was not selected",
    note = "add the column to the `select` of the query"
)]
pub trait Contains<C: ColumnSpec, I>: sealed::Selection {
    /// What [`Row::get`] returns: [`Value::Borrowed`] if the column is required, otherwise an `Option` of it.
    type Output<'a>;

    /// Lends the value of the column.
    #[doc(hidden)]
    fn get(values: &Self::Values) -> Self::Output<'_>;
}

/// The position of a column in itself.
pub struct Here;

/// The position `I` within element `N` of a tuple.
pub struct Element<const N: usize, I>(std::marker::PhantomData<I>);

impl<C: ColumnSpec> Contains<C, Here> for Column<C> {
    type Output<'a> = Option<<C::Value as Value>::Borrowed<'a>>;

    fn get(value: &Option<C::Value>) -> Self::Output<'_> {
        value.as_ref().map(C::Value::borrow)
    }
}

impl<C: ColumnSpec> Contains<C, Here> for Required<C> {
    type Output<'a> = <C::Value as Value>::Borrowed<'a>;

    fn get(value: &C::Value) -> Self::Output<'_> {
        value.borrow()
    }
}

/// Lets a tuple contain what its element `$index` of type `$element` contains.
macro_rules! impl_contains {
    (($($name:ident),*) $element:ident $index:tt) => {
        #[diagnostic::do_not_recommend]
        impl<Spec: ColumnSpec, Inner, $($name: sealed::Selection),*> Contains<Spec, Element<$index, Inner>> for ($($name,)*)
        where
            $element: Contains<Spec, Inner>,
        {
            type Output<'a> = $element::Output<'a>;

            fn get(values: &Self::Values) -> Self::Output<'_> {
                $element::get(&values.$index)
            }
        }
    };
}
pub(crate) use impl_contains;

/// Turns a tuple of rows into a row of the tuple.
macro_rules! impl_from_rows {
    ($($name:ident $index:tt),*) => {
        impl<$($name: sealed::Selection),*> From<($(crate::Row<$name>,)*)> for crate::Row<($($name,)*)> {
            fn from(rows: ($(crate::Row<$name>,)*)) -> Self {
                crate::Row::new(($(rows.$index.values,)*))
            }
        }
    };
}
pub(crate) use impl_from_rows;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Selection, response::Cell, test_table::*};

    fn row<S: Selection<TestTable>>(selection: S, cells: Vec<Cell>) -> Row<S> {
        Row::new(selection.decode(&mut cells.into_iter()).unwrap())
    }

    #[test]
    fn values_are_read_by_their_column() {
        // Both columns have the same type, so mixing them up would compile.
        let cells = || vec![Cell::Integer(1), Cell::Integer(2)];
        let int_first = row((INT.required(), SIZE.required()), cells());
        assert_eq!((int_first.get(INT), int_first.get(SIZE)), (1, 2));
        let size_first = row((SIZE.required(), INT.required()), cells());
        assert_eq!((size_first.get(INT), size_first.get(SIZE)), (2, 1));
    }

    #[test]
    fn a_single_column_gives_a_row() {
        let row = row(TEXT.required(), vec![Cell::Text("a".into())]);
        assert_eq!(row.get(TEXT), "a");
    }

    #[test]
    fn text_and_arrays_are_lent_and_not_copied() {
        let cells = vec![
            Cell::Text("a".into()),
            Cell::Array(vec![Cell::Integer(1), Cell::Integer(2)]),
        ];
        let row = row((TEXT, INTS.required()), cells);
        let (text, ints): (Option<&str>, &[i32]) = (row.get(TEXT), row.get(INTS));
        assert_eq!((text, ints), (Some("a"), [1, 2].as_slice()));
        // Every call returns the same memory.
        assert_eq!(row.get(INTS).as_ptr(), ints.as_ptr());
        assert_eq!(row.get(TEXT).map(str::as_ptr), text.map(str::as_ptr));
    }

    #[test]
    fn only_required_columns_have_no_option() {
        let row = row((INT, LONG, TEXT.required()), {
            vec![Cell::Integer(1), Cell::Null, Cell::Text("a".into())]
        });
        let (int, long, text): (Option<i32>, Option<i64>, &str) =
            (row.get(INT), row.get(LONG), row.get(TEXT));
        assert_eq!((int, long, text), (Some(1), None, "a"));
    }

    #[test]
    fn nesting_makes_no_difference() {
        let row = row(
            ((INT, TEXT.required()), LONG, ((BOOLEAN,),)),
            vec![
                Cell::Integer(1),
                Cell::Text("a".into()),
                Cell::Null,
                Cell::Bool(true),
            ],
        );
        assert_eq!(row.get(INT), Some(1));
        assert_eq!(row.get(TEXT), "a");
        assert_eq!(row.get(LONG), None);
        assert_eq!(row.get(BOOLEAN), Some(true));
    }

    #[test]
    fn functions_can_take_any_row_with_a_column() {
        fn double<S, I>(row: &Row<S>) -> i32
        where
            S: Selection<TestTable> + for<'a> Contains<Int, I, Output<'a> = i32>,
        {
            row.get(INT) * 2
        }
        let cells = vec![Cell::Null, Cell::Integer(4)];
        assert_eq!(double(&row((LONG, INT.required()), cells)), 8);
        assert_eq!(double(&row(INT.required(), vec![Cell::Integer(5)])), 10);
    }

    #[test]
    fn a_row_of_values_equals_a_decoded_one() {
        let selection = ((INT, TEXT.required()), LONG, INTS.required(), TEXTS);
        let texts = ["b".to_string()];
        // The type is that of the selection, and the literals need no conversion.
        let mut built = Row::from((
            Row::from((INT.with(Some(1)), TEXT.required().with("a"))),
            LONG.with(None),
            INTS.required().with(&[1, 2]),
            TEXTS.with(Some(&texts)),
        ));
        let debug = format!("{built:?}");
        assert_eq!(built.get(INT), Some(1));
        assert_eq!(built.get(TEXT), "a");
        assert_eq!(built.get(LONG), None);
        assert_eq!(built.get(INTS), [1, 2]);
        assert_eq!(built.get(TEXTS), Some(texts.as_slice()));
        built = row(
            selection,
            vec![
                Cell::Integer(1),
                Cell::Text("a".into()),
                Cell::Null,
                Cell::Array(vec![Cell::Integer(1), Cell::Integer(2)]),
                Cell::Array(vec![Cell::Text("b".into())]),
            ],
        );
        assert_eq!(format!("{built:?}"), debug);
    }

    #[test]
    fn a_single_column_with_a_value_is_a_row() {
        let float: Row<Required<Float>> = FLOAT.required().with(0.1);
        assert_eq!(float.get(FLOAT), 0.1);
        let boolean: Row<Column<Boolean>> = BOOLEAN.with(Some(true));
        assert_eq!(boolean.get(BOOLEAN), Some(true));
    }

    #[test]
    fn rows_need_nothing_from_their_columns() {
        fn check<X: Clone + fmt::Debug + Send + Sync + 'static>(_: X) {}
        check(row((INT, TEXT), vec![Cell::Null, Cell::Null]));
    }

    #[test]
    fn debug_shows_names_and_values() {
        let cells = vec![Cell::Integer(1), Cell::Text("a".into()), Cell::Null];
        let row = row((INT, (TEXT.required(), SIZE)), cells);
        assert_eq!(
            format!("{row:?}"),
            r#"Row { int: Some(1), text: "a", size: None }"#
        );
        assert_eq!(format!("{:?}", row.clone()), format!("{row:?}"));
    }
}
