use std::{fmt, marker::PhantomData};

use crate::{Batches, Client, Column, Condition, Error, Integer, Required, Selection, Table};

/// A query on the table `T`, returning the [selection](Selection) `S`.
///
/// ```
/// # mod gaia_source {
/// #     use gaia_access::Column;
/// #     pub struct Table;
/// #     impl gaia_access::Table for Table {
/// #         const NAME: &'static str = "gaiadr3.gaia_source";
/// #     }
/// #     pub fn query() -> gaia_access::Query<Table> { gaia_access::Query::new() }
/// #     pub const DESIGNATION: Column<Table, String> = Column::new("designation");
/// #     pub const TEFF_GSPPHOT: Column<Table, f32> = Column::new("teff_gspphot");
/// #     pub const PHOT_G_MEAN_MAG: Column<Table, f32> = Column::new("phot_g_mean_mag");
/// # }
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
/// # Ok::<(), gaia_access::Error>(())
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

    /// Chooses what to return for each row. The type of the rows follows from it, see [`Selection::Row`].
    ///
    /// ```
    /// # struct GaiaSource;
    /// # impl gaia_access::Table for GaiaSource {
    /// #     const NAME: &'static str = "gaiadr3.gaia_source";
    /// # }
    /// # struct ApClass;
    /// # impl gaia_access::Table for ApClass {
    /// #     const NAME: &'static str = "gaiadr4.ap_class";
    /// # }
    /// # use gaia_access::{Column, Query};
    /// const RA: Column<GaiaSource, f64> = Column::new("ra");
    ///
    /// Query::<GaiaSource>::new().select(RA);
    /// ```
    ///
    /// Columns of another table do not compile:
    ///
    /// ```compile_fail,E0277
    /// # struct GaiaSource;
    /// # impl gaia_access::Table for GaiaSource {
    /// #     const NAME: &'static str = "gaiadr3.gaia_source";
    /// # }
    /// # struct ApClass;
    /// # impl gaia_access::Table for ApClass {
    /// #     const NAME: &'static str = "gaiadr4.ap_class";
    /// # }
    /// # use gaia_access::{Column, Query};
    /// const RA: Column<GaiaSource, f64> = Column::new("ra");
    ///
    /// Query::<ApClass>::new().select(RA);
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
    /// # struct GaiaSource;
    /// # impl gaia_access::Table for GaiaSource {
    /// #     const NAME: &'static str = "gaiadr3.gaia_source";
    /// # }
    /// # struct ApClass;
    /// # impl gaia_access::Table for ApClass {
    /// #     const NAME: &'static str = "gaiadr4.ap_class";
    /// # }
    /// # use gaia_access::{Column, Query};
    /// const RA: Column<GaiaSource, f64> = Column::new("ra");
    ///
    /// Query::<GaiaSource>::new().filter(RA.lt(5.0));
    /// ```
    ///
    /// Conditions on another table do not compile:
    ///
    /// ```compile_fail,E0308
    /// # struct GaiaSource;
    /// # impl gaia_access::Table for GaiaSource {
    /// #     const NAME: &'static str = "gaiadr3.gaia_source";
    /// # }
    /// # struct ApClass;
    /// # impl gaia_access::Table for ApClass {
    /// #     const NAME: &'static str = "gaiadr4.ap_class";
    /// # }
    /// # use gaia_access::{Column, Query};
    /// const RA: Column<GaiaSource, f64> = Column::new("ra");
    ///
    /// Query::<ApClass>::new().filter(RA.lt(5.0));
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
    /// # struct GaiaSource;
    /// # impl gaia_access::Table for GaiaSource {
    /// #     const NAME: &'static str = "gaiadr3.gaia_source";
    /// # }
    /// # use gaia_access::{Column, Query};
    /// const RA: Column<GaiaSource, f64> = Column::new("ra");
    ///
    /// let count = Query::<GaiaSource>::new().filter(RA.lt(5.0)).count()?;
    /// # Ok::<(), gaia_access::Error>(())
    /// ```
    pub fn count(&self) -> Result<u64, Error> {
        Client::new().count(self)
    }

    /// A query for the number of rows that fulfil the conditions. It ignores `top`, which the archive would apply to
    /// the single row of the result.
    pub(crate) fn counting(&self) -> Query<T, Required<T, i64>> {
        Query {
            selection: Column::new("COUNT(*)").required(),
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
    /// This is a shortcut for [`Client::fetch`] with default settings. A result that reaches the archive's
    /// limit of 50,000 rows is an error, see there. Use [`fetch_batched`](Query::fetch_batched) for larger results.
    ///
    /// The archive is often overloaded, which is an error as well. [`Client::retry`] repeats the request instead.
    ///
    /// ```no_run
    /// # struct GaiaSource;
    /// # impl gaia_access::Table for GaiaSource {
    /// #     const NAME: &'static str = "gaiadr3.gaia_source";
    /// # }
    /// # use gaia_access::{Column, Query};
    /// const RA: Column<GaiaSource, f64> = Column::new("ra");
    ///
    /// for ra in Query::<GaiaSource>::new().select(RA.required()).top(3).fetch()? {
    ///     println!("{ra}");
    /// }
    /// # Ok::<(), gaia_access::Error>(())
    /// ```
    ///
    /// A query without a selection cannot be sent:
    ///
    /// ```compile_fail,E0599
    /// # struct GaiaSource;
    /// # impl gaia_access::Table for GaiaSource {
    /// #     const NAME: &'static str = "gaiadr3.gaia_source";
    /// # }
    /// # use gaia_access::Query;
    /// Query::<GaiaSource>::new().fetch();
    /// ```
    pub fn fetch(&self) -> Result<Vec<S::Row>, Error> {
        Client::new().fetch(self)
    }

    /// Downloads results of any size, in batches of up to 50,000 rows.
    ///
    /// This is a shortcut for [`Client::fetch_batched`] with default settings. See there for the choice of the key.
    ///
    /// ```no_run
    /// # mod gaia_source {
    /// #     use gaia_access::Column;
    /// #     pub struct Table;
    /// #     impl gaia_access::Table for Table {
    /// #         const NAME: &'static str = "gaiadr3.gaia_source";
    /// #     }
    /// #     pub fn query() -> gaia_access::Query<Table> { gaia_access::Query::new() }
    /// #     pub const SOURCE_ID: Column<Table, i64> = Column::new("source_id");
    /// #     pub const RA: Column<Table, f64> = Column::new("ra");
    /// #     pub const PHOT_G_MEAN_MAG: Column<Table, f32> = Column::new("phot_g_mean_mag");
    /// # }
    /// use gaia_source as gs;
    ///
    /// let query = gs::query()
    ///     .select(gs::RA.required())
    ///     .filter(gs::PHOT_G_MEAN_MAG.lt(11.0));
    /// for batch in query.fetch_batched(gs::SOURCE_ID) {
    ///     for ra in batch? {
    ///         println!("{ra}");
    ///     }
    /// }
    /// # Ok::<(), gaia_access::Error>(())
    /// ```
    pub fn fetch_batched<V: Integer>(&self, key: Column<T, V>) -> Batches<T, S> {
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
        fn brightest<T: Table, S: Selection<T>>(
            selection: S,
            magnitude: Column<T, f32>,
        ) -> Query<T, S> {
            Query::new().select(selection).filter(magnitude.lt(5.0))
        }
        assert!(brightest(LONG, FLOAT).to_adql().is_ok());

        // Every selection can be copied, so fetch_batched needs no further bound.
        fn with_text() -> Query<TestTable, impl Selection<TestTable, Row = (i64, Option<String>)>> {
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
