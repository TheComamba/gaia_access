use std::{fmt, iter::FusedIterator};

use crate::{Client, Column, Error, Query, Selection, Table, client::ROW_LIMIT, selection::Keyed};

/// Downloads the result of a query in several requests, and so returns more rows than the archive does at once.
/// Created by [`Client::fetch_batched`] and [`Query::fetch_batched`].
///
/// Each step of the iterator returns up to 50,000 rows. Most steps send one request, but a step sends another one when
/// the answer has no rows, so a batch is never empty.
///
/// The rows are sorted by the key column, and those whose key is null come last. Their order within the same key is
/// arbitrary.
///
/// The iterator keeps copies of the client and the query, so it can outlive them.
///
/// # Errors
///
/// After an error, the next step repeats the failed request. No rows are lost or returned twice, so a long download can
/// go on when the archive was overloaded for a while:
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
/// use std::{thread::sleep, time::Duration};
///
/// use gaia_access::Error;
/// use gaia_source as gs;
///
/// let query = gs::query()
///     .select(gs::RA.required())
///     .filter(gs::PHOT_G_MEAN_MAG.lt(11.0));
/// let mut stars = Vec::new();
/// let mut failures = 0;
/// for batch in query.fetch_batched(gs::SOURCE_ID) {
///     match batch {
///         Ok(rows) => {
///             stars.extend(rows);
///             failures = 0;
///         }
///         Err(Error::Service { status: 503, .. }) if failures < 10 => {
///             failures += 1;
///             sleep(Duration::from_secs(20));
///         }
///         Err(error) => return Err(error),
///     }
/// }
/// # Ok::<(), gaia_access::Error>(())
/// ```
///
/// **An error does not end the iterator.** Many errors do not go away, for example [`Error::InvalidQuery`],
/// [`Error::Truncated`] or a rejected query. The iterator then returns the same error forever, so a loop that just
/// skips errors never ends. Stop at the first error, or limit the number of retries as above.
///
/// [`Error::Truncated`] means that at least 50,000 rows have the same key, or that at least 50,000 have none, so that
/// this key cannot divide them. Use another key, or leave out the latter with a filter on
/// [`is_not_null`](Column::is_not_null).
#[must_use = "an iterator sends nothing until it is used"]
pub struct Batches<T, S> {
    client: Client,
    query: Query<T, S>,
    /// Integers of every size are read as `i64`.
    key: Column<T, i64>,
    /// The largest number of rows in a request.
    batch_size: usize,
    /// How many rows the query's `top` still allows.
    remaining: Option<usize>,
    next: Page,
}

/// The rows to request next. Only changes when a request succeeds.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Page {
    /// All that have a key.
    First,
    /// Those with a larger key.
    After(i64),
    /// Those whose key is null. They are never part of the other pages.
    WithoutKey,
    End,
}

impl<T: Table, S: Selection<T>> Batches<T, S> {
    pub(crate) fn new(client: Client, query: Query<T, S>, key: &'static str) -> Self {
        Batches {
            client,
            remaining: query.top,
            query,
            key: Column::new(key),
            batch_size: ROW_LIMIT,
            next: Page::First,
        }
    }

    #[cfg(test)]
    fn batch_size(mut self, rows: usize) -> Self {
        self.batch_size = rows;
        self
    }

    /// Sends one request and returns its rows, which can be none.
    fn fetch_page(&mut self) -> Result<Vec<S::Row>, Error> {
        let limit = self
            .remaining
            .map_or(self.batch_size, |rows| rows.min(self.batch_size));
        let condition = match self.next {
            Page::First => self.key.is_not_null(),
            Page::After(key) => self.key.gt(key),
            Page::WithoutKey => self.key.is_null(),
            Page::End => return Ok(Vec::new()),
        };
        // The archive accepts the key twice, so it does not matter if the user selects it as well.
        let selection = Keyed {
            selection: &self.query.selection,
            key: self.key,
        };
        let page = self.query.part(selection, condition, limit);
        let mut adql = page.to_adql()?;
        if self.next != Page::WithoutKey {
            adql.push_str(" ORDER BY ");
            adql.push_str(self.key.name());
        }
        if limit == 0 {
            self.next = Page::End;
            return Ok(Vec::new());
        }

        let response = self.client.send(&adql)?;
        if response.row_count() > limit {
            return Err(Error::InvalidResponse(format!(
                "there are {} rows, but at most {limit} were requested",
                response.row_count()
            )));
        }
        let mut rows = response.into_rows(&page.selection)?;
        self.check_keys(rows.iter().map(|(_, key)| *key))?;

        let next = if self.remaining == Some(rows.len()) {
            Page::End
        } else if rows.len() < limit {
            match self.next {
                Page::WithoutKey => Page::End,
                _ => Page::WithoutKey,
            }
        } else {
            // There can be more rows with the last key, so all of them are left for the next request. Nothing remains
            // if all rows have the same key, or none.
            let last = rows.last().and_then(|(_, key)| *key);
            let complete = rows.partition_point(|(_, key)| *key < last);
            rows.truncate(complete);
            match rows.last() {
                Some((_, Some(key))) => Page::After(*key),
                _ => return Err(Error::Truncated { limit }),
            }
        };

        self.next = next;
        self.remaining = self.remaining.map(|remaining| remaining - rows.len());
        Ok(rows.into_iter().map(|(row, _)| row).collect())
    }

    /// Fails if the rows are not the requested ones or not sorted. Going on would lose or repeat rows.
    fn check_keys(&self, keys: impl Iterator<Item = Option<i64>>) -> Result<(), Error> {
        let invalid = |message| {
            let name = self.key.name();
            Err(Error::InvalidResponse(format!("column {name}: {message}")))
        };
        let mut previous = None;
        for key in keys {
            match (self.next, key) {
                (Page::WithoutKey, None) => {}
                (Page::WithoutKey, Some(key)) => {
                    return invalid(format!("found {key}, but only null was requested"));
                }
                (_, None) => return invalid("found null, which was not requested".to_string()),
                (Page::After(last), Some(key)) if key <= last => {
                    return invalid(format!(
                        "found {key}, but only values above {last} were requested"
                    ));
                }
                (_, Some(key)) if previous.is_some_and(|previous| key < previous) => {
                    return invalid(format!("the rows are not sorted, {key} comes too late"));
                }
                _ => previous = key,
            }
        }
        Ok(())
    }
}

impl<T: Table, S: Selection<T>> Iterator for Batches<T, S> {
    type Item = Result<Vec<S::Row>, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        while self.next != Page::End {
            match self.fetch_page() {
                Ok(rows) if rows.is_empty() => {}
                result => return Some(result),
            }
        }
        None
    }
}

impl<T: Table, S: Selection<T>> FusedIterator for Batches<T, S> {}

// A derived implementation would require the same trait of T.
impl<T, S: fmt::Debug> fmt::Debug for Batches<T, S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Batches")
            .field("client", &self.client)
            .field("query", &self.query)
            .field("key", &self.key)
            .field("batch_size", &self.batch_size)
            .field("remaining", &self.remaining)
            .field("next", &self.next)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Condition,
        test_server::{Answer, Server},
        test_table::*,
    };

    /// Rows of `INT` and the key `LONG`, as the archive sends them.
    fn rows(rows: &[(i32, Option<i64>)]) -> Answer {
        let rows: Vec<_> = rows
            .iter()
            .map(|(int, key)| match key {
                Some(key) => format!("[{int},{key}]"),
                None => format!("[{int},null]"),
            })
            .collect();
        Answer::table(2, &rows.join(","))
    }

    fn overloaded() -> Answer {
        Answer::new(503, "overloaded")
    }

    /// Downloads `INT` in batches by the key `LONG`, and asserts that exactly these requests are sent. Each is given
    /// without what all of them have in common.
    #[track_caller]
    fn assert_batches<const N: usize, const M: usize>(
        batch_size: usize,
        top: Option<usize>,
        exchange: [(&str, Answer); N],
        expected: [&[i32]; M],
    ) {
        let (requests, answers): (Vec<_>, Vec<_>) = exchange.into_iter().unzip();
        let server = Server::start(answers);
        let mut query = query().select(INT.required());
        query.top = top;
        let client = server.client();
        let batches = client.fetch_batched(&query, LONG).batch_size(batch_size);
        let batches: Result<Vec<_>, _> = batches.collect();
        assert_eq!(batches.unwrap(), expected);
        assert_requests(&server, &requests);
    }

    /// `expected` are numbers of rows and conditions, such as `3 long > 5`.
    #[track_caller]
    fn assert_requests(server: &Server, expected: &[&str]) {
        let expected: Vec<_> = expected
            .iter()
            .map(|request| {
                let (top, condition) = request.split_once(' ').unwrap();
                let order = match condition {
                    "long IS NULL" => "",
                    _ => " ORDER BY long",
                };
                format!("SELECT TOP {top} int, long FROM test.table WHERE ({condition}){order}")
            })
            .collect();
        let requests = server.requests();
        let requests: Vec<_> = requests.iter().map(|request| request.adql()).collect();
        assert_eq!(requests, expected);
    }

    /// The first error of a download with a batch size of 3 that gets these answers.
    fn first_error(answers: impl IntoIterator<Item = Answer>) -> String {
        let server = Server::start(answers);
        let query = query().select(INT.required());
        let client = server.client();
        let mut batches = client.fetch_batched(&query, LONG).batch_size(3);
        batches.find_map(Result::err).unwrap().to_string()
    }

    const FIRST: &str = "3 long IS NOT NULL";
    const NULL: &str = "3 long IS NULL";

    #[test]
    fn rows_with_the_last_key_of_a_full_batch_are_requested_again() {
        assert_batches(
            3,
            None,
            [
                (FIRST, rows(&[(1, Some(-5)), (2, Some(-5)), (3, Some(7))])),
                (
                    "3 long > -5",
                    rows(&[(3, Some(7)), (4, Some(8)), (5, Some(8))]),
                ),
                ("3 long > 7", rows(&[(5, Some(8)), (4, Some(8))])),
                (NULL, rows(&[])),
            ],
            [&[1, 2], &[3], &[5, 4]],
        );
    }

    #[test]
    fn a_result_can_end_exactly_with_a_batch() {
        assert_batches(
            3,
            None,
            [
                (FIRST, rows(&[(1, Some(1)), (2, Some(2)), (3, Some(3))])),
                ("3 long > 2", rows(&[(3, Some(3))])),
                (NULL, rows(&[])),
            ],
            [&[1, 2], &[3]],
        );
    }

    #[test]
    fn an_empty_result_has_no_batches() {
        assert_batches(3, None, [(FIRST, rows(&[])), (NULL, rows(&[]))], []);
    }

    #[test]
    fn rows_without_a_key_come_last() {
        assert_batches(
            3,
            None,
            [
                (FIRST, rows(&[(1, Some(1))])),
                (NULL, rows(&[(2, None), (3, None)])),
            ],
            [&[1], &[2, 3]],
        );
        assert_batches(
            3,
            None,
            [(FIRST, rows(&[])), (NULL, rows(&[(2, None)]))],
            [&[2]],
        );
    }

    #[test]
    fn top_limits_the_total() {
        let first = || rows(&[(1, Some(1)), (2, Some(2)), (3, Some(3))]);
        // Within the first batch.
        assert_batches(
            3,
            Some(2),
            [("2 long IS NOT NULL", rows(&[(1, Some(1)), (2, Some(1))]))],
            [&[1, 2]],
        );
        // Exactly with the first batch, so no row has to be requested again.
        assert_batches(3, Some(3), [(FIRST, first())], [&[1, 2, 3]]);
        // Beyond the first batch.
        assert_batches(
            3,
            Some(4),
            [
                (FIRST, first()),
                ("2 long > 2", rows(&[(3, Some(3)), (4, Some(3))])),
            ],
            [&[1, 2], &[3, 4]],
        );
        // Within the rows without a key.
        assert_batches(
            3,
            Some(4),
            [
                (FIRST, rows(&[(1, Some(1)), (2, Some(2))])),
                ("2 long IS NULL", rows(&[(3, None), (4, None)])),
            ],
            [&[1, 2], &[3, 4]],
        );
        // Beyond the result.
        assert_batches(
            3,
            Some(9),
            [(FIRST, rows(&[(1, Some(1))])), (NULL, rows(&[(2, None)]))],
            [&[1], &[2]],
        );
    }

    #[test]
    fn top_zero_sends_nothing() {
        assert_batches(3, Some(0), [], []);
        // The query is checked all the same.
        let query = query().select(INT).filter(DOUBLE.lt(f64::NAN)).top(0);
        let result = Client::new().fetch_batched(&query, LONG).next();
        assert!(matches!(result, Some(Err(Error::InvalidQuery(_)))));
    }

    #[test]
    fn a_key_that_fills_a_batch_truncates_the_result() {
        let server = Server::start([
            rows(&[(1, Some(1)), (2, Some(2)), (3, Some(2))]),
            rows(&[(2, Some(2)), (3, Some(2)), (4, Some(2))]),
            rows(&[(2, Some(2)), (3, Some(2)), (4, Some(2))]),
        ]);
        let query = query().select(INT.required());
        let client = server.client();
        let mut batches = client.fetch_batched(&query, LONG).batch_size(3);
        assert_eq!(batches.next().unwrap().unwrap(), [1]);
        for _ in 0..2 {
            let result = batches.next();
            assert!(matches!(result, Some(Err(Error::Truncated { limit: 3 }))));
        }
        assert_requests(&server, &[FIRST, "3 long > 1", "3 long > 1"]);
    }

    #[test]
    fn too_many_rows_without_a_key_truncate_the_result() {
        let nulls = || rows(&[(1, None), (2, None), (3, None)]);
        assert!(first_error([rows(&[]), nulls()]).contains("at most 3 rows"));
        // Unless they are all that the query asks for.
        assert_batches(
            3,
            Some(3),
            [(FIRST, rows(&[])), (NULL, nulls())],
            [&[1, 2, 3]],
        );
    }

    #[test]
    fn keys_can_have_every_value() {
        assert_batches(
            2,
            None,
            [
                (
                    "2 long IS NOT NULL",
                    rows(&[(1, Some(i64::MIN)), (2, Some(0))]),
                ),
                (
                    "2 long > -9223372036854775808",
                    rows(&[(2, Some(0)), (3, Some(i64::MAX))]),
                ),
                ("2 long > 0", rows(&[(3, Some(i64::MAX))])),
                ("2 long IS NULL", rows(&[])),
            ],
            [&[1], &[2], &[3]],
        );
    }

    #[test]
    fn every_error_repeats_the_same_batch() {
        let server = Server::start([
            overloaded(),
            rows(&[(1, Some(1)), (2, Some(2)), (3, Some(3))]),
            overloaded(),
            Answer::nothing(),
            // The value of a row cannot be read, then that of a key.
            Answer::table(2, "[3,3],[null,4]"),
            Answer::table(2, "[3,3],[4,false]"),
            rows(&[(3, Some(3)), (4, Some(4))]),
            overloaded(),
            rows(&[(5, None)]),
        ]);
        let query = query().select(INT.required()).top(6);
        let client = server.client();
        let batches = client.fetch_batched(&query, LONG).batch_size(3);
        // An iterator that does not recover would never end.
        let results: Vec<_> = batches.map(Result::ok).take(20).collect();
        let (failure, batch) = (None, |rows: &[i32]| Some(rows.to_vec()));
        assert_eq!(
            results,
            [
                failure.clone(),
                batch(&[1, 2]),
                failure.clone(),
                failure.clone(),
                failure.clone(),
                failure.clone(),
                batch(&[3, 4]),
                failure,
                batch(&[5]),
            ]
        );
        let after = "3 long > 2";
        let null = "2 long IS NULL";
        assert_requests(
            &server,
            &[FIRST, FIRST, after, after, after, after, after, null, null],
        );
    }

    #[test]
    fn nothing_follows_the_end() {
        let server = Server::start([rows(&[(1, Some(1))]), rows(&[]), rows(&[(2, None)])]);
        let query = query().select(INT);
        let client = server.client();
        let mut batches = client.fetch_batched(&query, LONG).batch_size(3);
        assert!(batches.next().is_some());
        for _ in 0..3 {
            assert!(batches.next().is_none());
        }
        assert_eq!(server.requests().len(), 2);
    }

    #[test]
    fn answers_with_the_wrong_rows_are_errors() {
        let first = || rows(&[(1, Some(1)), (2, Some(2)), (3, Some(3))]);
        let cases = [
            (
                vec![rows(&[(1, Some(1)), (2, Some(3)), (3, Some(2))])],
                "column long: the rows are not sorted, 2 comes too late",
            ),
            (
                vec![first(), rows(&[(2, Some(2)), (3, Some(3))])],
                "column long: found 2, but only values above 2 were requested",
            ),
            (
                vec![rows(&[(1, Some(1)), (2, None)])],
                "column long: found null, which was not requested",
            ),
            (
                vec![rows(&[]), rows(&[(1, None), (2, Some(2))])],
                "column long: found 2, but only null was requested",
            ),
            (
                vec![rows(&[(1, Some(1)); 4])],
                "there are 4 rows, but at most 3 were requested",
            ),
            (
                vec![Answer::longs([1])],
                "the table has 1 columns instead of 2",
            ),
        ];
        for (answers, expected) in cases {
            let error = first_error(answers);
            assert_eq!(
                error,
                format!("cannot read the archive's answer: {expected}")
            );
        }
    }

    #[test]
    fn the_whole_query_is_part_of_every_request() {
        let server = Server::start([
            Answer::table(4, r#"[1,"a",1,1],[2,null,2,2]"#),
            Answer::table(4, r#"[2,null,2,2]"#),
            Answer::table(4, ""),
        ]);
        let query = query()
            // Contains the key as well.
            .select((INT.required(), (TEXT, SIZE)))
            .filter(SIZE.gt(0).or(TEXT.is_null()))
            .filter(SIZE.ne(5));
        let client = server.client();
        let batches = client.fetch_batched(&query, SIZE).batch_size(2);
        let rows: Vec<_> = batches.flat_map(Result::unwrap).collect();
        assert_eq!(
            rows,
            [(1, (Some("a".to_string()), Some(1))), (2, (None, Some(2)))]
        );
        let start = "SELECT TOP 2 int, text, \"size\", \"size\" FROM test.table WHERE \
                     ((\"size\" > 0) OR (text IS NULL)) AND (\"size\" <> 5) AND";
        let requests = server.requests();
        let requests: Vec<_> = requests.iter().map(|request| request.adql()).collect();
        assert_eq!(
            requests,
            [
                format!("{start} (\"size\" IS NOT NULL) ORDER BY \"size\""),
                format!("{start} (\"size\" > 1) ORDER BY \"size\""),
                format!("{start} (\"size\" IS NULL)"),
            ]
        );
    }

    #[test]
    fn the_limit_of_the_archive_is_the_default() {
        let server = Server::start([rows(&[(1, Some(1)); 50_000])]);
        let query = query().select(INT);
        let result = server.client().fetch_batched(&query, LONG).next();
        assert!(matches!(
            result,
            Some(Err(Error::Truncated { limit: 50_000 }))
        ));
        assert_requests(&server, &["50000 long IS NOT NULL"]);
    }

    #[test]
    fn integers_of_every_size_can_be_the_key() {
        fn check<V: crate::Integer>(key: Column<TestTable, V>, name: &str) {
            let query = query().select(INT);
            let batches = query.fetch_batched(key);
            assert_eq!(batches.key.name(), name);
        }
        check(LONG, "long");
        check(INT, "int");
        check(SHORT, "short");
        check(BYTE, "byte");
    }

    #[test]
    fn a_loop_can_contain_the_whole_query() {
        let server = Server::start([rows(&[(1, Some(1))]), rows(&[])]);
        let mut found = Vec::new();
        for batch in server
            .client()
            .fetch_batched(&query().select(INT.required()).top(5), LONG)
        {
            found.extend(batch.unwrap());
        }
        assert_eq!(found, [1]);
        // The shortcut always uses the archive, so this is a query that sends nothing.
        let batch = query().select(INT).top(0).fetch_batched(LONG).next();
        assert!(batch.is_none());
    }

    #[test]
    fn batches_do_not_depend_on_anything_else() {
        fn check<X: Send + Sync + FusedIterator + 'static>(batches: X) -> X {
            batches
        }
        // The query does not exist any more when its batches are used.
        let batches = check(query().select(INT).top(5).fetch_batched(LONG));
        let shown = format!("{batches:?}");
        for part in ["Column(\"int\")", "Column(\"long\")", "Some(5)", "First"] {
            assert!(shown.contains(part), "{shown}");
        }
        // This needs a copy of the selection, which is possible for the largest tuple, too.
        let i = INT;
        let selection = (i, i, i, i, i, i, i, i, i, i, i, i, i, i, i, i);
        let _ = check(query().select(selection).fetch_batched(LONG));
    }

    /// What the archive returns for a table with the columns `int` and `long`. Rows with the same key are in another
    /// order each time. Every third request fails.
    fn evaluate(table: &[(i32, Option<i64>)], request: usize, adql: &str) -> Answer {
        if request % 3 == 2 {
            return overloaded();
        }
        let adql = adql.strip_prefix("SELECT TOP ").unwrap();
        let (top, adql) = adql
            .split_once(" int, long FROM test.table WHERE (long ")
            .unwrap();
        let mut found = table.to_vec();
        if request % 2 == 1 {
            found.reverse();
        }
        match adql {
            "IS NULL)" => found.retain(|(_, key)| key.is_none()),
            _ => {
                let condition = adql.strip_suffix(") ORDER BY long").unwrap();
                let after = condition
                    .strip_prefix("> ")
                    .map(|key| key.parse::<i64>().unwrap());
                if after.is_none() {
                    assert_eq!(condition, "IS NOT NULL");
                }
                // None is smaller than every key.
                found.retain(|(_, key)| *key > after);
                found.sort_by_key(|(_, key)| *key);
            }
        }
        found.truncate(top.parse().unwrap());
        rows(&found)
    }

    #[test]
    fn no_row_is_lost_or_repeated() {
        let keys: [&[Option<i64>]; 5] = [
            &[],
            &[None, None, None],
            &[Some(3), Some(1), Some(2), Some(i64::MAX), Some(i64::MIN)],
            &[
                Some(2),
                None,
                Some(1),
                Some(2),
                Some(-4),
                Some(2),
                None,
                Some(5),
                Some(5),
            ],
            &[Some(7), Some(7), Some(7), Some(7), None, Some(9)],
        ];
        for keys in keys {
            let table: Vec<_> = (0..).zip(keys.iter().copied()).collect();
            let requests = std::sync::atomic::AtomicUsize::new(0);
            let server = {
                let (table, requests) = (table.clone(), std::sync::Arc::new(requests));
                Server::evaluating(move |adql| {
                    let request = requests.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    evaluate(&table, request, adql)
                })
            };
            let mut sorted = keys.to_vec();
            // Rows without a key come last.
            sorted.sort_by_key(|key| (key.is_none(), *key));

            for batch_size in 1..=keys.len() + 1 {
                for top in (0..=keys.len() + 1).map(Some).chain([None]) {
                    let case = format!("{keys:?}, batch size {batch_size}, top {top:?}");
                    // A group of rows with the same key cannot be divided, unless top is reached before that matters.
                    let truncated_at = (0..sorted.len()).find(|&start| {
                        let size = sorted.iter().filter(|key| **key == sorted[start]).count();
                        size >= batch_size && top.is_none_or(|top| top > start + batch_size)
                    });

                    let mut query = query().select(INT.required());
                    query.top = top;
                    let client = server.client();
                    let mut batches = client.fetch_batched(&query, LONG).batch_size(batch_size);
                    let mut found = Vec::new();
                    let truncated = loop {
                        match batches.next() {
                            Some(Ok(batch)) => {
                                assert!((1..=batch_size).contains(&batch.len()), "{case}");
                                found.extend(batch);
                            }
                            Some(Err(Error::Service { status: 503, .. })) => {}
                            Some(Err(Error::Truncated { .. })) => break true,
                            Some(Err(error)) => panic!("{case}: {error}"),
                            None => break false,
                        }
                    };

                    assert_eq!(truncated, truncated_at.is_some(), "{case}");
                    let count = truncated_at.unwrap_or(sorted.len().min(top.unwrap_or(usize::MAX)));
                    let found_keys: Vec<_> = found.iter().map(|row| keys[*row as usize]).collect();
                    assert_eq!(found_keys, sorted[..count], "{case}");
                    found.sort();
                    found.dedup();
                    assert_eq!(found.len(), count, "{case}");
                }
            }
        }
    }

    /// The other live tests are in `tests/live.rs`, where the size of the batches cannot be changed.
    #[test]
    #[ignore = "needs the archive"]
    fn the_archive_returns_the_same_rows_in_batches_as_at_once() {
        struct Columns;
        impl Table for Columns {
            const NAME: &'static str = "tap_schema.columns";
        }
        const TABLE_NAME: Column<Columns, String> = Column::new("table_name");
        const COLUMN_NAME: Column<Columns, String> = Column::new("column_name");
        const SIZE: Column<Columns, i32> = Column::new("\"size\"");

        // The sizes repeat up to 50 times, and most of this table have none.
        let condition: Condition<Columns> =
            SIZE.is_not_null().or(TABLE_NAME.eq("gaiadr3.vari_cepheid"));
        let query = Query::new()
            .select((TABLE_NAME.required(), COLUMN_NAME.required(), SIZE))
            .filter(condition);
        let batches = query.fetch_batched(SIZE).batch_size(90);
        let (mut count, mut failures) = (0, 0);
        let mut found = Vec::new();
        for batch in batches {
            match batch {
                Ok(rows) => {
                    count += 1;
                    found.extend(rows);
                }
                Err(Error::Service { status: 503, .. }) if failures < 10 => {
                    failures += 1;
                    std::thread::sleep(std::time::Duration::from_secs(20));
                }
                Err(error) => panic!("{error}"),
            }
        }
        assert!(count > 3, "{count}");
        assert!(found.iter().any(|(_, _, size)| size.is_none()));
        let mut expected = query.fetch().unwrap();
        found.sort();
        expected.sort();
        assert_eq!(found, expected);
    }
}
