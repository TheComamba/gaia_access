use crate::{Column, Error, Required, Table, Value, response::Cell};

/// What a query selects from the table `T`: a column, a [required](Column::required) column, or a tuple of up to 16
/// selections.
///
/// Because tuples can contain tuples, there is no limit to the number of columns. The trait is sealed, so it cannot
/// be implemented for other types.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be selected from the table `{T}`",
    note = "select a column of this table, or a tuple of up to 16 of them, which can be nested"
)]
pub trait Selection<T: Table>: sealed::Selection + Clone {
    /// The type of a row: `Option<V>` for a column of type `V`, `V` if it is required, and a tuple for a tuple.
    type Row;

    /// Appends the selected columns in ADQL.
    #[doc(hidden)]
    fn columns(&self, names: &mut Vec<&'static str>);

    /// Reads one row. `cells` yields the values of the columns in the same order as `columns`.
    #[doc(hidden)]
    fn decode(&self, cells: &mut dyn Iterator<Item = Cell>) -> Result<Self::Row, Error>;
}

/// Other crates cannot name the traits in here, and so cannot implement the public traits that require them.
mod sealed {
    pub trait Selection {}
}

impl<T: Table, V: Value> sealed::Selection for Column<T, V> {}

impl<T: Table, V: Value> Selection<T> for Column<T, V> {
    type Row = Option<V>;

    fn columns(&self, names: &mut Vec<&'static str>) {
        names.push(self.name());
    }

    fn decode(&self, cells: &mut dyn Iterator<Item = Cell>) -> Result<Option<V>, Error> {
        let error = |message| Error::Decode {
            column: self.name().to_string(),
            message,
        };
        match cells.next() {
            None => Err(error("the value is missing in the row".to_string())),
            Some(Cell::Null) => Ok(None),
            Some(cell) => V::decode(cell).map(Some).map_err(error),
        }
    }
}

impl<T: Table, V: Value> sealed::Selection for Required<T, V> {}

impl<T: Table, V: Value> Selection<T> for Required<T, V> {
    type Row = V;

    fn columns(&self, names: &mut Vec<&'static str>) {
        self.column.columns(names);
    }

    fn decode(&self, cells: &mut dyn Iterator<Item = Cell>) -> Result<V, Error> {
        self.column.decode(cells)?.ok_or_else(|| Error::Decode {
            column: self.column.name().to_string(),
            message: "the value is null, but the column is required".to_string(),
        })
    }
}

/// Selects the key of a [batch](crate::Batches) in addition to what the user selects.
pub(crate) struct Keyed<'a, T, S> {
    pub(crate) selection: &'a S,
    pub(crate) key: Column<T, i64>,
}

// A derived implementation would require the same trait of T and S.
impl<T, S> Clone for Keyed<'_, T, S> {
    fn clone(&self) -> Self {
        Keyed {
            selection: self.selection,
            key: self.key,
        }
    }
}

impl<T: Table, S: sealed::Selection> sealed::Selection for Keyed<'_, T, S> {}

impl<T: Table, S: Selection<T>> Selection<T> for Keyed<'_, T, S> {
    type Row = (S::Row, Option<i64>);

    fn columns(&self, names: &mut Vec<&'static str>) {
        self.selection.columns(names);
        self.key.columns(names);
    }

    fn decode(&self, cells: &mut dyn Iterator<Item = Cell>) -> Result<Self::Row, Error> {
        Ok((self.selection.decode(cells)?, self.key.decode(cells)?))
    }
}

macro_rules! impl_tuple {
    ($($name:ident $index:tt),*) => {
        impl<$($name: sealed::Selection),*> sealed::Selection for ($($name,)*) {}

        impl<T: Table, $($name: Selection<T>),*> Selection<T> for ($($name,)*) {
            type Row = ($($name::Row,)*);

            fn columns(&self, names: &mut Vec<&'static str>) {
                $(self.$index.columns(names);)*
            }

            fn decode(&self, cells: &mut dyn Iterator<Item = Cell>) -> Result<Self::Row, Error> {
                Ok(($(self.$index.decode(cells)?,)*))
            }
        }
    };
}

impl_tuple!(A 0);
impl_tuple!(A 0, B 1);
impl_tuple!(A 0, B 1, C 2);
impl_tuple!(A 0, B 1, C 2, D 3);
impl_tuple!(A 0, B 1, C 2, D 3, E 4);
impl_tuple!(A 0, B 1, C 2, D 3, E 4, F 5);
impl_tuple!(A 0, B 1, C 2, D 3, E 4, F 5, G 6);
impl_tuple!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7);
impl_tuple!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8);
impl_tuple!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9);
impl_tuple!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9, K 10);
impl_tuple!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9, K 10, L 11);
impl_tuple!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9, K 10, L 11, M 12);
impl_tuple!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9, K 10, L 11, M 12, N 13);
impl_tuple!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9, K 10, L 11, M 12, N 13, O 14);
impl_tuple!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9, K 10, L 11, M 12, N 13, O 14, P 15);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_table::*;

    fn names<S: Selection<TestTable>>(selection: &S) -> Vec<&'static str> {
        let mut names = Vec::new();
        selection.columns(&mut names);
        names
    }

    fn decode<S: Selection<TestTable>>(selection: &S, cells: Vec<Cell>) -> Result<S::Row, Error> {
        selection.decode(&mut cells.into_iter())
    }

    /// Takes a selection of 1 to 16 columns and compares it with the numbers from 0 on, so that a swapped, repeated or
    /// missing element of any tuple is noticed.
    macro_rules! assert_tuple {
        ($($index:literal),*) => {{
            let selection = ($(Column::<TestTable, i32>::new(stringify!($index)),)*);
            assert_eq!(names(&selection), [$(stringify!($index)),*]);
            let cells = vec![$(Cell::Integer($index)),*];
            assert_eq!(decode(&selection, cells).unwrap(), ($(Some($index),)*));
        }};
    }

    #[test]
    fn tuples_of_every_size_keep_their_order() {
        assert_tuple!(0);
        assert_tuple!(0, 1);
        assert_tuple!(0, 1, 2);
        assert_tuple!(0, 1, 2, 3);
        assert_tuple!(0, 1, 2, 3, 4);
        assert_tuple!(0, 1, 2, 3, 4, 5);
        assert_tuple!(0, 1, 2, 3, 4, 5, 6);
        assert_tuple!(0, 1, 2, 3, 4, 5, 6, 7);
        assert_tuple!(0, 1, 2, 3, 4, 5, 6, 7, 8);
        assert_tuple!(0, 1, 2, 3, 4, 5, 6, 7, 8, 9);
        assert_tuple!(0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10);
        assert_tuple!(0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11);
        // Comparing and printing tuples is only possible with up to 12 elements.
    }

    #[test]
    fn large_tuples_keep_their_order() {
        macro_rules! assert_large_tuple {
            ($($index:tt),*) => {{
                let selection = ($(Column::<TestTable, i32>::new(stringify!($index)).required(),)*);
                assert_eq!(names(&selection), [$(stringify!($index)),*]);
                let row = decode(&selection, vec![$(Cell::Integer($index)),*]);
                let Ok(row) = row else { panic!("the row was not decoded") };
                $(assert_eq!(row.$index, $index);)*
            }};
        }
        assert_large_tuple!(0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12);
        assert_large_tuple!(0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13);
        assert_large_tuple!(0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14);
        assert_large_tuple!(0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15);
    }

    #[test]
    fn nested_tuples_give_nested_rows() {
        let selection = ((INT, TEXT.required()), LONG, ((BOOLEAN,),));
        assert_eq!(names(&selection), ["int", "text", "long", "boolean"]);
        let cells = vec![
            Cell::Integer(1),
            Cell::Text("a".into()),
            Cell::Null,
            Cell::Bool(true),
        ];
        assert_eq!(
            decode(&selection, cells).unwrap(),
            ((Some(1), "a".to_string()), None, ((Some(true),),))
        );
    }

    #[test]
    fn a_missing_value_is_an_error_that_names_the_column() {
        let error = decode(&(INT, LONG), vec![Cell::Integer(1)]).unwrap_err();
        assert_eq!(
            error.to_string(),
            "cannot read a value of column long: the value is missing in the row"
        );
        assert!(decode(&INT.required(), vec![]).is_err());
    }

    #[test]
    fn a_required_column_reports_nulls_and_wrong_types_differently() {
        let error = |cell| decode(&INT.required(), vec![cell]).unwrap_err().to_string();
        assert_eq!(
            error(Cell::Null),
            "cannot read a value of column int: the value is null, but the column is required"
        );
        assert_eq!(
            error(Cell::Bool(true)),
            "cannot read a value of column int: expected an integer, found true"
        );
    }
}
