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
pub trait Selection<T: Table>: sealed::Selection {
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
