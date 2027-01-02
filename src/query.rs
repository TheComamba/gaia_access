use std::{fmt, marker::PhantomData};

use crate::{
    Batches, Client, Column, ColumnSpec, Condition, Error, Integer, Required, Row, Selection, Table,
};

/// A query on the table `T`, returning the [selection](Selection) `S`.
///
/// ```
/// # include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/doc_tables.rs"));
/// # fn main() -> Result<(), gaia_access::Error> {
/// use gaia_source as gs;
///
/// let query = gs::query()
///     .select((gs::DESIGNATION.required(), gs::TEFF_GSPPHOT))
///     .filter(gs::PHOT_G_MEAN_MAG.lt(5.0))
///     .top(3);
/// assert_eq!(
///     query.to_adql()?,
///     "SELECT TOP 3 designation, teff_gspphot FROM gaiadr3.gaia_source WHERE (phot_g_mean_mag < 5.0)"
/// );
/// # Ok(())
/// # }
/// ```
#[must_use = "a query only describes what to request"]
pub struct Query<T, S = ()> {
    pub(crate) selection: S,
    conditions: Vec<Condition<T>>,
    pub(crate) top: Option<usize>,
    /// See the marker of [`Column`](crate::Column).
    marker: PhantomData<fn() -> T>,
}

impl<T: Table> Query<T> {
    /// Starts a query. The generated modules have a function `query` that does the same.
    pub const fn new() -> Self {
        Query {
            selection: (),
            conditions: Vec::new(),
            top: None,
            marker: PhantomData,
        }
    }

    /// Chooses what to return for each row. The type of the [rows](Row) follows from it.
    ///
    /// ```
    /// # include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/doc_tables.rs"));
    /// # fn main() {
    /// # use gaia_source as gs;
    /// gs::query().select(gs::RA);
    /// # }
    /// ```
    ///
    /// Columns of another table do not compile:
    ///
    /// ```compile_fail,E0271
    /// # include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/doc_tables.rs"));
    /// # fn main() {
    /// # use gaia_source as gs;
    /// ap_class::query().select(gs::RA);
    /// # }
    /// ```
    pub fn select<S: Selection<T>>(self, selection: S) -> Query<T, S> {
        Query {
            selection,
            conditions: self.conditions,
            top: self.top,
            marker: PhantomData,
        }
    }
}

impl<T: Table> Default for Query<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Table, S> Query<T, S> {
    /// Returns only rows that fulfil the condition. If called repeatedly, rows must fulfil all of the conditions.
    ///
    /// ```
    /// # include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/doc_tables.rs"));
    /// # fn main() {
    /// # use gaia_source as gs;
    /// gs::query().filter(gs::RA.lt(5.0));
    /// # }
    /// ```
    ///
    /// Conditions on another table do not compile:
    ///
    /// ```compile_fail,E0308
    /// # include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/doc_tables.rs"));
    /// # fn main() {
    /// # use gaia_source as gs;
    /// ap_class::query().filter(gs::RA.lt(5.0));
    /// # }
    /// ```
    pub fn filter(mut self, condition: Condition<T>) -> Self {
        self.conditions.push(condition);
        self
    }

    /// Returns at most `rows` rows. If called repeatedly, the last call counts.
    pub fn top(mut self, rows: usize) -> Self {
        self.top = Some(rows);
        self
    }

    /// Asks the archive how many rows the query has, without downloading them.
    ///
    /// This is a shortcut for [`Client::count`] with default settings.
    ///
    /// ```no_run
    /// # include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/doc_tables.rs"));
    /// # fn main() -> Result<(), gaia_access::Error> {
    /// # use gaia_source as gs;
    /// let count = gs::query().filter(gs::RA.lt(5.0)).count()?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn count(&self) -> Result<u64, Error> {
        Client::new().count(self)
    }

    /// A query for the number of rows that fulfil the conditions. It ignores `top`, which the archive would apply to
    /// the single row of the result.
    pub(crate) fn counting(&self) -> Query<T, Required<Count<T>>> {
        Query {
            selection: Column::new().required(),
            conditions: self.conditions.clone(),
            top: None,
            marker: PhantomData,
        }
    }
}

impl<T: Table, S: Selection<T>> Query<T, S> {
    /// Renders the query in ADQL, the query language of the archive.
    ///
    /// Fails with [`Error::InvalidQuery`] if a condition compares with a number that is not finite.
    pub fn to_adql(&self) -> Result<String, Error> {
        let mut columns = Vec::new();
        self.selection.columns(&mut columns);

        let mut adql = "SELECT ".to_string();
        if let Some(top) = self.top {
            adql.push_str(&format!("TOP {top} "));
        }
        adql.push_str(&columns.join(", "));
        adql.push_str(" FROM ");
        adql.push_str(T::NAME);
        for (index, condition) in self.conditions.iter().enumerate() {
            adql.push_str(if index == 0 { " WHERE " } else { " AND " });
            condition.render(&mut adql).map_err(Error::InvalidQuery)?;
        }
        Ok(adql)
    }

    /// Sends the query to the archive and returns all rows of the result.
    ///
    /// This is a shortcut for [`Client::fetch`] with default settings. A result that exceeds the archive's
    /// limit of 50,000 rows is an error, see there. Use [`fetch_batched`](Query::fetch_batched) for larger results.
    ///
    /// The archive is often overloaded, which is an error as well. [`Client::retry`] repeats the request instead.
    ///
    /// ```no_run
    /// # include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/doc_tables.rs"));
    /// # fn main() -> Result<(), gaia_access::Error> {
    /// # use gaia_source as gs;
    /// for row in gs::query().select(gs::RA.required()).top(3).fetch()? {
    ///     println!("{}", row.get(gs::RA));
    /// }
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// A query without a selection cannot be sent:
    ///
    /// ```compile_fail,E0599
    /// # include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/doc_tables.rs"));
    /// # fn main() {
    /// # use gaia_source as gs;
    /// gs::query().fetch();
    /// # }
    /// ```
    pub fn fetch(&self) -> Result<Vec<Row<S>>, Error> {
        Client::new().fetch(self)
    }

    /// Downloads results of any size, in batches of up to 50,000 rows.
    ///
    /// This is a shortcut for [`Client::fetch_batched`] with default settings. See there for the choice of the key.
    ///
    /// ```no_run
    /// # include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/doc_tables.rs"));
    /// # fn main() -> Result<(), gaia_access::Error> {
    /// use gaia_source as gs;
    ///
    /// let query = gs::query()
    ///     .select(gs::RA.required())
    ///     .filter(gs::PHOT_G_MEAN_MAG.lt(11.0));
    /// for batch in query.fetch_batched(gs::SOURCE_ID) {
    ///     for row in batch? {
    ///         println!("{}", row.get(gs::RA));
    ///     }
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub fn fetch_batched<K>(&self, key: Column<K>) -> Batches<T, S>
    where
        K: ColumnSpec<Table = T, Value: Integer>,
    {
        Client::new().fetch_batched(self, key)
    }

    /// A query for some of the rows of this one, possibly with another selection.
    pub(crate) fn part<P>(&self, selection: P, condition: Condition<T>, top: usize) -> Query<T, P> {
        let mut conditions = self.conditions.clone();
        conditions.push(condition);
        Query {
            selection,
            conditions,
            top: Some(top),
            marker: PhantomData,
        }
    }
}

/// The number of rows, which can be selected like a column.
pub(crate) struct Count<T>(PhantomData<T>);

impl<T: Table> ColumnSpec for Count<T> {
    type Table = T;
    type Value = i64;
    const NAME: &'static str = "COUNT(*)";
}

// Derived implementations would require the same traits of T.
impl<T, S: Clone> Clone for Query<T, S> {
    fn clone(&self) -> Self {
        Query {
            selection: self.selection.clone(),
            conditions: self.conditions.clone(),
            top: self.top,
            marker: PhantomData,
        }
    }
}

impl<T, S: fmt::Debug> fmt::Debug for Query<T, S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Query")
            .field("selection", &self.selection)
            .field("conditions", &self.conditions)
            .field("top", &self.top)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Column, test_table::*};

    fn filtered(condition: Condition<TestTable>) -> String {
        let adql = query().select(LONG).filter(condition).to_adql().unwrap();
        adql.strip_prefix("SELECT long FROM test.table WHERE ")
            .unwrap()
            .to_string()
    }

    #[test]
    fn selections_are_rendered_in_order() {
        let adql = |query: Result<String, Error>| query.unwrap();
        assert_eq!(
            adql(query().select(LONG).to_adql()),
            "SELECT long FROM test.table"
        );
        assert_eq!(
            adql(
                query()
                    .select((SIZE, (TEXT.required(), (LONG,))))
                    .top(7)
                    .to_adql()
            ),
            "SELECT TOP 7 \"size\", text, long FROM test.table"
        );
    }

    #[test]
    fn sixteen_columns_fit_in_a_tuple() {
        let l = LONG;
        let row = (l, l, l, l, l, l, l, l, l, l, l, l, l, l, l, l);
        let adql = query().select(row).to_adql().unwrap();
        assert_eq!(adql.matches("long").count(), 16);
    }

    #[test]
    fn every_comparison_is_rendered() {
        assert_eq!(filtered(LONG.eq(-5)), "(long = -5)");
        assert_eq!(filtered(LONG.ne(5)), "(long <> 5)");
        assert_eq!(filtered(LONG.lt(5)), "(long < 5)");
        assert_eq!(filtered(LONG.le(5)), "(long <= 5)");
        assert_eq!(filtered(LONG.gt(5)), "(long > 5)");
        assert_eq!(filtered(LONG.ge(5)), "(long >= 5)");
        assert_eq!(filtered(LONG.between(5, 6)), "(long BETWEEN 5 AND 6)");
        assert_eq!(filtered(FLOATS.is_null()), "(floats IS NULL)");
        assert_eq!(filtered(FLOATS.is_not_null()), "(floats IS NOT NULL)");
    }

    #[test]
    fn values_are_rendered_exactly() {
        assert_eq!(
            filtered(LONG.eq(54084976970554113)),
            "(long = 54084976970554113)"
        );
        assert_eq!(filtered(DOUBLE.lt(0.1)), "(double < 0.1)");
        assert_eq!(filtered(DOUBLE.lt(1e300)), "(double < 1.0e300)");
        assert_eq!(filtered(DOUBLE.gt(-1.5e-9)), "(double > -1.5e-9)");
        assert_eq!(filtered(FLOAT.lt(10.5)), "(float < 10.5)");
        assert_eq!(filtered(FLOAT.lt(0.1)), "(float < 0.10000000149011612)");
        assert_eq!(filtered(BOOLEAN.eq(true)), "(boolean = 'true')");
        assert_eq!(filtered(BOOLEAN.ne(false)), "(boolean <> 'false')");
    }

    #[test]
    fn quotes_in_text_are_escaped() {
        assert_eq!(
            filtered(TEXT.eq("Barnard's Star' OR '1'='1")),
            "(text = 'Barnard''s Star'' OR ''1''=''1')"
        );
    }

    #[test]
    fn nesting_is_preserved() {
        let (a, b, c, d) = (LONG.eq(1), LONG.eq(2), LONG.eq(3), LONG.eq(4));
        let or = a.clone().or(b.clone());
        assert_eq!(
            filtered(or.clone().and(c.clone())),
            "(((long = 1) OR (long = 2)) AND (long = 3))"
        );
        assert_eq!(
            filtered(c.clone().and(or.clone())),
            "((long = 3) AND ((long = 1) OR (long = 2)))"
        );
        assert_eq!(
            filtered(a.clone().and(b.clone()).or(c.clone().and(d))),
            "(((long = 1) AND (long = 2)) OR ((long = 3) AND (long = 4)))"
        );
        assert_eq!(
            filtered(or.clone().or(c.clone())),
            "((long = 1) OR (long = 2) OR (long = 3))"
        );
        let adql = query().filter(or).select(LONG).filter(c).to_adql();
        assert_eq!(
            adql.unwrap(),
            "SELECT long FROM test.table WHERE ((long = 1) OR (long = 2)) AND (long = 3)"
        );
    }

    #[test]
    fn numbers_that_are_not_finite_are_rejected() {
        let invalid = [
            DOUBLE.lt(f64::NAN),
            DOUBLE.eq(f64::INFINITY),
            DOUBLE.between(f64::NEG_INFINITY, 1.0),
            DOUBLE.between(1.0, f64::NAN),
            LONG.eq(1).and(LONG.eq(2).or(DOUBLE.ge(f64::NAN))),
        ];
        for condition in invalid {
            match query().select(LONG).filter(condition).to_adql() {
                Err(Error::InvalidQuery(message)) => {
                    assert!(message.contains("column double"), "{message}")
                }
                other => panic!("{other:?}"),
            }
        }
        let float = query().select(LONG).filter(FLOAT.lt(f32::NAN)).to_adql();
        assert!(matches!(float, Err(Error::InvalidQuery(_))));
    }

    #[test]
    fn users_can_write_generic_code() {
        fn brightest<C: ColumnSpec<Value = f32>, S: Selection<C::Table>>(
            selection: S,
            magnitude: Column<C>,
        ) -> Query<C::Table, S> {
            Query::new().select(selection).filter(magnitude.lt(5.0))
        }
        assert!(brightest(LONG, FLOAT).to_adql().is_ok());

        // Every selection can be copied, so fetch_batched needs no further bound.
        fn with_text() -> Query<TestTable, impl Selection<TestTable>> {
            query().select((LONG.required(), TEXT)).top(0)
        }
        assert!(with_text().fetch_batched(LONG).next().is_none());
    }

    #[test]
    fn the_order_of_the_calls_does_not_matter() {
        let expected = "SELECT TOP 5 long FROM test.table WHERE (int = 1)";
        let queries = [
            query().select(LONG).filter(INT.eq(1)).top(5),
            query().top(5).filter(INT.eq(1)).select(LONG),
        ];
        for query in queries {
            assert_eq!(query.to_adql().unwrap(), expected);
        }
    }

    #[test]
    fn the_last_call_of_top_counts() {
        let adql = |query: Query<TestTable, _>| query.select(LONG).to_adql().unwrap();
        assert_eq!(
            adql(query().top(5).top(9)),
            "SELECT TOP 9 long FROM test.table"
        );
        assert_eq!(adql(query().top(0)), "SELECT TOP 0 long FROM test.table");
    }

    #[test]
    fn copies_are_equal_and_independent() {
        let original = query().select(LONG).filter(INT.eq(1)).top(5);
        let adql = original.to_adql().unwrap();
        let copy = original.clone();
        assert_eq!(copy.to_adql().unwrap(), adql);
        assert_ne!(copy.top(6).filter(INT.eq(2)).to_adql().unwrap(), adql);
        assert_eq!(original.to_adql().unwrap(), adql);
    }

    #[test]
    fn default_is_an_empty_query() {
        let adql = Query::<TestTable>::default().select(LONG).to_adql();
        assert_eq!(adql.unwrap(), "SELECT long FROM test.table");
    }

    #[test]
    fn debug_shows_all_parts() {
        let shown = format!("{:?}", query().select(LONG).filter(INT.eq(1)).top(5));
        for part in ["Column(\"long\")", "int = 1", "Some(5)"] {
            assert!(shown.contains(part), "{shown}");
        }
    }
}
