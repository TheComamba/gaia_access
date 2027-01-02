use std::fmt::DebugStruct;

use crate::{
    Column, ColumnSpec, Contains, Error, Required, Table, Value,
    response::Cell,
    row::{Element, impl_contains, impl_from_rows},
};

/// What a query selects from the table `T`: a column, a [required](Column::required) column, or a tuple of up to 16
/// selections.
///
/// Because tuples can contain tuples, there is no limit to the number of columns. The trait is sealed, so it cannot
/// be implemented for other types.
///
/// The result consists of [rows](crate::Row) of this selection.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be selected from the table `{T}`",
    note = "select a column of this table, or a tuple of up to 16 of them, which can be nested"
)]
pub trait Selection<T: Table>: sealed::Selection + Clone {}

/// Other crates cannot name the traits in here, and so cannot implement the public traits that require them.
pub(crate) mod sealed {
    use super::{Cell, DebugStruct, Error};

    /// The part of a selection that does not depend on the table.
    pub trait Selection {
        /// What a row stores: `Option<V>` for a column of type `V`, `V` if it is required, and a tuple for a tuple.
        type Values: Clone;

        /// Appends the selected columns in ADQL.
        fn columns(&self, names: &mut Vec<&'static str>);

        /// Reads one row. `cells` yields the values of the columns in the same order as `columns`.
        fn decode(&self, cells: &mut dyn Iterator<Item = Cell>) -> Result<Self::Values, Error>;

        /// Adds the names and values of the columns to the debug output of a row.
        fn debug(values: &Self::Values, row: &mut DebugStruct<'_, '_>);
    }
}

/// Reads the next value, which belongs to the column of this name.
fn decode<V: Value>(name: &str, cells: &mut dyn Iterator<Item = Cell>) -> Result<Option<V>, Error> {
    let error = |message| Error::Decode {
        column: name.to_string(),
        message,
    };
    match cells.next() {
        None => Err(error("the value is missing in the row".to_string())),
        Some(Cell::Null) => Ok(None),
        Some(cell) => V::decode(cell).map(Some).map_err(error),
    }
}

impl<C: ColumnSpec> Selection<C::Table> for Column<C> {}

impl<C: ColumnSpec> sealed::Selection for Column<C> {
    type Values = Option<C::Value>;

    fn columns(&self, names: &mut Vec<&'static str>) {
        names.push(C::NAME);
    }

    fn decode(&self, cells: &mut dyn Iterator<Item = Cell>) -> Result<Self::Values, Error> {
        decode(C::NAME, cells)
    }

    fn debug(value: &Self::Values, row: &mut DebugStruct<'_, '_>) {
        row.field(C::NAME.trim_matches('"'), value);
    }
}

impl<C: ColumnSpec> Selection<C::Table> for Required<C> {}

impl<C: ColumnSpec> sealed::Selection for Required<C> {
    type Values = C::Value;

    fn columns(&self, names: &mut Vec<&'static str>) {
        names.push(C::NAME);
    }

    fn decode(&self, cells: &mut dyn Iterator<Item = Cell>) -> Result<Self::Values, Error> {
        decode(C::NAME, cells)?.ok_or_else(|| Error::Decode {
            column: C::NAME.to_string(),
            message: "the value is null, but the column is required".to_string(),
        })
    }

    fn debug(value: &Self::Values, row: &mut DebugStruct<'_, '_>) {
        row.field(C::NAME.trim_matches('"'), value);
    }
}

/// Selects the key of a [batch](crate::Batches) in addition to what the user selects.
#[derive(Clone)]
pub(crate) struct Keyed<'a, S> {
    pub(crate) selection: &'a S,
    /// The name of a column of integers.
    pub(crate) key: &'static str,
}

impl<T: Table, S: Selection<T>> Selection<T> for Keyed<'_, S> {}

impl<S: sealed::Selection> sealed::Selection for Keyed<'_, S> {
    type Values = (S::Values, Option<i64>);

    fn columns(&self, names: &mut Vec<&'static str>) {
        self.selection.columns(names);
        names.push(self.key);
    }

    fn decode(&self, cells: &mut dyn Iterator<Item = Cell>) -> Result<Self::Values, Error> {
        Ok((self.selection.decode(cells)?, decode(self.key, cells)?))
    }

    fn debug((values, key): &Self::Values, row: &mut DebugStruct<'_, '_>) {
        S::debug(values, row);
        row.field("key", key);
    }
}

macro_rules! impl_tuple {
    ($($name:ident $index:tt),*) => {
        impl_tuple!(($($name),*) $($name $index),*);
    };
    // `$names` are all of the names once more, to repeat them for each element.
    ($names:tt $($name:ident $index:tt),*) => {
        impl<T: Table, $($name: Selection<T>),*> Selection<T> for ($($name,)*) {}

        impl<$($name: sealed::Selection),*> sealed::Selection for ($($name,)*) {
            type Values = ($($name::Values,)*);

            fn columns(&self, names: &mut Vec<&'static str>) {
                $(self.$index.columns(names);)*
            }

            fn decode(&self, cells: &mut dyn Iterator<Item = Cell>) -> Result<Self::Values, Error> {
                Ok(($(self.$index.decode(cells)?,)*))
            }

            fn debug(values: &Self::Values, row: &mut DebugStruct<'_, '_>) {
                $($name::debug(&values.$index, row);)*
            }
        }

        impl_from_rows!($($name $index),*);

        $(impl_contains!($names $name $index);)*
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
    use crate::{Row, test_table::*};

    fn names<S: Selection<TestTable>>(selection: &S) -> Vec<&'static str> {
        let mut names = Vec::new();
        selection.columns(&mut names);
        names
    }

    fn decode<S: Selection<TestTable>>(
        selection: &S,
        cells: Vec<Cell>,
    ) -> Result<S::Values, Error> {
        selection.decode(&mut cells.into_iter())
    }

    fn row_of<S: Selection<TestTable>>(_: &S, values: S::Values) -> Row<S> {
        Row::new(values)
    }

    /// A column with a number as its name.
    enum Numbered<const N: usize> {}

    impl<const N: usize> ColumnSpec for Numbered<N> {
        type Table = TestTable;
        type Value = i32;
        const NAME: &'static str = [
            "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15",
        ][N];
    }

    /// Takes a selection of 1 to 16 columns and compares it with the numbers from 0 on, so that a swapped, repeated or
    /// missing element of any tuple is noticed.
    macro_rules! assert_tuple {
        ($($index:literal),*) => {{
            let selection = ($(Column::<Numbered<$index>>::new(),)*);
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
                let selection = ($(Column::<Numbered<$index>>::new().required(),)*);
                assert_eq!(names(&selection), [$(stringify!($index)),*]);
                let row = decode(&selection, vec![$(Cell::Integer($index)),*]);
                let Ok(row) = row else { panic!("the row was not decoded") };
                $(assert_eq!(row.$index, $index);)*
                // Reading by column finds the same values.
                let row = row_of(&selection, row);
                $(assert_eq!(row.get(Column::<Numbered<$index>>::new()), $index);)*
                // So it does in a row that was put together.
                let row = Row::from(($(Column::<Numbered<$index>>::new().required().with($index),)*));
                $(assert_eq!(row.get(Column::<Numbered<$index>>::new()), $index);)*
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
