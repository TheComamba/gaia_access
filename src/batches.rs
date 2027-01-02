use std::{fmt, iter::FusedIterator};

use crate::{
    Client, Condition, Error, Query, Row, Selection, Table, client::ROW_LIMIT, selection::Keyed,
};

/// Downloads the result of a query in several requests, and so returns more rows than the archive does at once.
/// Created by [`Client::fetch_batched`] and [`Query::fetch_batched`].
///
/// Each step of the iterator returns up to 50,000 rows, or up to the [`batch_size`](Batches::batch_size). Most steps
/// send one request, but a step sends another one when the answer has no rows, so a batch is never empty.
///
/// The last step [counts](Client::count) the rows of the query, unless its [`top`](Query::top) was reached. If there are
/// more than were returned, it is an [`Error::Incomplete`] instead of `None`.
///
/// The rows are sorted by the key column, and those whose key is null come last. Their order within the same key is
/// arbitrary.
///
/// The iterator keeps copies of the client and the query, so it can outlive them.
///
/// # Errors
///
/// The archive is often overloaded for minutes. A long download should therefore use a client that
/// [repeats](Client::retry) requests:
///
/// ```no_run
/// # include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/doc_tables.rs"));
/// # fn main() -> Result<(), gaia_access::Error> {
/// use std::time::Duration;
///
/// use gaia_access::Client;
/// use gaia_source as gs;
///
/// let client = Client::new().retry(10, Duration::from_secs(20));
/// let query = gs::query()
///     .select(gs::RA.required())
///     .filter(gs::PHOT_G_MEAN_MAG.lt(11.0));
/// let mut stars = Vec::new();
/// for batch in client.fetch_batched(&query, gs::SOURCE_ID) {
///     stars.extend(batch?);
/// }
/// # Ok(())
/// # }
/// ```
///
/// If an error that can go away is returned all the same, the next step repeats the failed request. No rows are lost or
/// returned twice, so the download can still go on.
///
/// An error that does not go away is returned once and ends the iterator. These are:
///
/// - [`Error::InvalidQuery`], [`Error::Truncated`], [`Error::Incomplete`] and [`Error::Decode`],
/// - [`Error::Http`] if the answer [is too large](crate::HttpError::is_too_large),
/// - [`Error::Service`] with a status from 300 to 499, such as a rejected query, except for 408 and 429.
///
/// The iterator then returns `None`, as it does after the last batch. So **do not skip errors**, for example with
/// [`flatten`](Iterator::flatten): an incomplete download would look like a complete one. Calling
/// [`batch_size`](Batches::batch_size) lets the iterator go on where it stopped, because another size can help. Only
/// after an [`Error::Incomplete`], the download has to start again, because it is unknown which rows are missing.
///
/// **All other errors do not end the iterator**, even if they last, for example because there is no network. A loop
/// that skips them may never end. Stop at the first error, or limit how often the loop goes on after one.
///
/// [`Error::Truncated`] means that the rows with the same key, or those with none, fill a whole batch, so that this key
/// cannot divide them. Use another key, or leave out the latter with a filter on
/// [`is_not_null`](crate::Column::is_not_null).
#[must_use = "an iterator sends nothing until it is used"]
pub struct Batches<T, S> {
    client: Client,
    query: Query<T, S>,
    /// The name of the key. Integers of every size are read as `i64`.
    key: &'static str,
    /// The largest number of rows in a request. Only checked when it is used.
    batch_size: usize,
    /// How many rows the query's `top` still allows.
    remaining: Option<usize>,
    /// How many rows were returned.
    received: u64,
    next: Page,
    /// An error occurred that repeating the request would not solve.
    failed: bool,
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
    /// None, but the number of rows that should have been returned.
    Count,
    End,
}

impl<T: Table, S: Selection<T>> Batches<T, S> {
    pub(crate) fn new(client: Client, query: Query<T, S>, key: &'static str) -> Self {
        Batches {
            client,
            remaining: query.top,
            query,
            key,
            batch_size: ROW_LIMIT,
            received: 0,
            next: Page::First,
            failed: false,
        }
    }

    /// How many rows to request at a time. The default is 50,000, which is also the largest possible value: the archive
    /// does not return more.
    ///
    /// Smaller batches help if the answers are larger than the
    /// [maximum response size](Client::max_response_size), or take longer than the [timeout](Client::timeout).
    ///
    /// The size has to be larger than the number of rows that share a key, or have none. Otherwise the result is an
    /// [`Error::Truncated`]. So even for a key without repeated values, it should be at least 2.
    ///
    /// Changing it during a download only affects the following batches. If an error ended the download, it goes on with
    /// the batch that failed.
    ///
    /// If `rows` is 0 or more than 50,000, nothing is sent, and the next step of the iterator is an
    /// [`Error::InvalidQuery`].
    pub fn batch_size(mut self, rows: usize) -> Self {
        self.batch_size = rows;
        self.failed = false;
        self
    }

    /// Sends one request and returns its rows, which can be none.
    fn fetch_page(&mut self) -> Result<Vec<Row<S>>, Error> {
        if !(1..=ROW_LIMIT).contains(&self.batch_size) {
            return Err(Error::InvalidQuery(format!(
                "the size of a batch has to be between 1 and {ROW_LIMIT}, not {}",
                self.batch_size
            )));
        }
        let limit = self
            .remaining
            .map_or(self.batch_size, |rows| rows.min(self.batch_size));
        let condition = match self.next {
            Page::First => format!("{} IS NOT NULL", self.key),
            Page::After(key) => format!("{} > {key}", self.key),
            Page::WithoutKey => format!("{} IS NULL", self.key),
            Page::Count => {
                self.check_count()?;
                self.next = Page::End;
                return Ok(Vec::new());
            }
            Page::End => return Ok(Vec::new()),
        };
        // The archive accepts the key twice, so it does not matter if the user selects it as well.
        let selection = Keyed {
            selection: &self.query.selection,
            key: self.key,
        };
        let page = self.query.part(selection, Condition::new(condition), limit);
        let mut adql = page.to_adql()?;
        if self.next != Page::WithoutKey {
            adql.push_str(" ORDER BY ");
            adql.push_str(self.key);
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
        let mut rows = response.into_values(&page.selection)?;
        self.check_keys(rows.iter().map(|(_, key)| *key))?;

        let next = if self.remaining == Some(rows.len()) {
            Page::End
        } else if rows.len() < limit {
            match self.next {
                Page::WithoutKey => Page::Count,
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
        self.received = self.received.saturating_add(rows.len() as u64);
        self.remaining = self
            .remaining
            .map(|remaining| remaining.saturating_sub(rows.len()));
        Ok(rows
            .into_iter()
            .map(|(values, _)| Row::new(values))
            .collect())
    }

    /// Fails if the archive left out rows. A page with fewer rows than requested is taken for the last one, which is
    /// wrong if the server has a lower limit.
    fn check_count(&self) -> Result<(), Error> {
        let expected = self.client.count(&self.query)?;
        if self.received < expected {
            return Err(Error::Incomplete {
                expected,
                received: self.received,
            });
        }
        Ok(())
    }

    /// Fails if the rows are not the requested ones or not sorted. Going on would lose or repeat rows.
    fn check_keys(&self, keys: impl Iterator<Item = Option<i64>>) -> Result<(), Error> {
        let invalid = |message| {
            let name = self.key;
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
    type Item = Result<Vec<Row<S>>, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        while !self.failed && self.next != Page::End {
            match self.fetch_page() {
                Ok(rows) if rows.is_empty() => {}
                Ok(rows) => return Some(Ok(rows)),
                Err(error) => {
                    self.failed = error.is_permanent();
                    return Some(Err(error));
                }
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
            .field("received", &self.received)
            .field("next", &self.next)
            .field("failed", &self.failed)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::{
        Column, ColumnSpec, Required,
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

    /// The values of `INT` in each batch.
    fn ints(batches: impl IntoIterator<Item = Vec<Row<Required<Int>>>>) -> Vec<Vec<i32>> {
        let batches = batches.into_iter();
        batches.map(|batch| values(&batch, INT)).collect()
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
        assert_eq!(ints(batches.unwrap()), expected);
        assert_requests(&server, &requests);
    }

    /// `expected` are numbers of rows and conditions, such as `3 long > 5`, or [`COUNT`].
    #[track_caller]
    fn assert_requests(server: &Server, expected: &[&str]) {
        let expected: Vec<_> = expected
            .iter()
            .map(|request| {
                if *request == COUNT {
                    return "SELECT COUNT(*) FROM test.table".to_string();
                }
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
    const COUNT: &str = "count";

    fn count(rows: i64) -> Answer {
        Answer::longs([rows])
    }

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
                (COUNT, count(5)),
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
                (COUNT, count(3)),
            ],
            [&[1, 2], &[3]],
        );
    }

    #[test]
    fn an_empty_result_has_no_batches() {
        assert_batches(
            3,
            None,
            [(FIRST, rows(&[])), (NULL, rows(&[])), (COUNT, count(0))],
            [],
        );
    }

    #[test]
    fn rows_without_a_key_come_last() {
        assert_batches(
            3,
            None,
            [
                (FIRST, rows(&[(1, Some(1))])),
                (NULL, rows(&[(2, None), (3, None)])),
                (COUNT, count(3)),
            ],
            [&[1], &[2, 3]],
        );
        assert_batches(
            3,
            None,
            [
                (FIRST, rows(&[])),
                (NULL, rows(&[(2, None)])),
                (COUNT, count(1)),
            ],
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
            [
                (FIRST, rows(&[(1, Some(1))])),
                (NULL, rows(&[(2, None)])),
                (COUNT, count(2)),
            ],
            [&[1], &[2]],
        );
    }

    #[test]
    fn missing_rows_are_reported_at_the_end() {
        // The server returns at most two rows, so the first batch looks like the last one.
        for (top, expected_count) in [(None, 5), (Some(4), 4)] {
            let server = Server::start([
                rows(&[(1, Some(1)), (2, Some(2))]),
                rows(&[]),
                overloaded(),
                count(5),
            ]);
            let mut query = query().select(INT.required());
            query.top = top;
            let mut batches = server.client().fetch_batched(&query, LONG).batch_size(3);
            assert_eq!(values(&batches.next().unwrap().unwrap(), INT), [1, 2]);
            // Only counting is repeated.
            let error = batches.next().unwrap().unwrap_err();
            assert!(matches!(error, Error::Service { status: 503, .. }));
            match batches.next() {
                Some(Err(Error::Incomplete { expected, received })) => {
                    assert_eq!((expected, received), (expected_count, 2));
                }
                other => panic!("{other:?}"),
            }
            assert!(batches.next().is_none());
            let null = if top.is_some() {
                "2 long IS NULL"
            } else {
                NULL
            };
            assert_requests(&server, &[FIRST, null, COUNT, COUNT]);
        }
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
            rows(&[]),
            count(4),
        ]);
        let query = query().select(INT.required());
        let client = server.client();
        let mut batches = client.fetch_batched(&query, LONG).batch_size(3);
        assert_eq!(values(&batches.next().unwrap().unwrap(), INT), [1]);
        let result = batches.next();
        assert!(matches!(result, Some(Err(Error::Truncated { limit: 3 }))));
        assert!(batches.next().is_none());
        // Larger batches solve it, and nothing is lost.
        let batches: Vec<_> = batches.batch_size(4).map(Result::unwrap).collect();
        assert_eq!(ints(batches), [[2, 3, 4]]);
        assert_requests(
            &server,
            &[FIRST, "3 long > 1", "4 long > 1", "4 long IS NULL", COUNT],
        );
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
                (COUNT, count(3)),
            ],
            [&[1], &[2], &[3]],
        );
    }

    #[test]
    fn errors_that_do_not_go_away_end_the_iterator() {
        for (answer, limit) in [
            (Answer::new(400, "rejected"), 1000),
            (Answer::new(302, ""), 1000),
            // The value of a row cannot be read, then that of a key, then the answer is too large.
            (Answer::table(2, "[null,3]"), 1000),
            (Answer::table(2, "[3,false]"), 1000),
            (rows(&[(3, Some(3))]), 5),
        ] {
            // Another request would succeed.
            let server = Server::start([answer, rows(&[(1, Some(1))])]);
            let query = query().select(INT.required());
            let client = server.client().max_response_size(limit);
            let mut batches = client.fetch_batched(&query, LONG).batch_size(3);
            let error = batches.next().unwrap().unwrap_err();
            for _ in 0..3 {
                assert!(batches.next().is_none(), "{error}");
            }
            assert_requests(&server, &[FIRST]);
        }
        // This one is not even sent.
        let query = query().select(INT).filter(DOUBLE.lt(f64::NAN));
        assert_eq!(query.fetch_batched(LONG).take(20).count(), 1);
    }

    #[test]
    fn temporary_errors_repeat_the_same_batch() {
        let server = Server::start([
            overloaded(),
            rows(&[(1, Some(1)), (2, Some(2)), (3, Some(3))]),
            overloaded(),
            Answer::nothing(),
            // Not JSON, then rows that were not requested.
            Answer::new(200, "busy"),
            rows(&[(2, Some(2)), (3, Some(3))]),
            rows(&[(3, Some(3)), (4, Some(4))]),
            overloaded(),
            rows(&[(5, None)]),
            overloaded(),
            count(5),
        ]);
        let query = query().select(INT.required()).top(6);
        let client = server.client();
        let batches = client.fetch_batched(&query, LONG).batch_size(3);
        // An iterator that does not recover would never end.
        let results = batches.map(|batch| batch.ok().map(|rows| values(&rows, INT)));
        let results: Vec<_> = results.take(20).collect();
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
                failure.clone(),
                batch(&[5]),
                failure,
            ]
        );
        let after = "3 long > 2";
        let null = "2 long IS NULL";
        assert_requests(
            &server,
            &[
                FIRST, FIRST, after, after, after, after, after, null, null, COUNT, COUNT,
            ],
        );
    }

    #[test]
    fn the_client_can_repeat_every_batch() {
        let server = Server::start([
            overloaded(),
            rows(&[(1, Some(1))]),
            overloaded(),
            rows(&[(2, None)]),
            overloaded(),
            count(2),
        ]);
        let query = query().select(INT.required());
        let client = server.client().retry(1, Duration::ZERO);
        let batches = client.fetch_batched(&query, LONG).batch_size(3);
        let batches: Result<Vec<_>, _> = batches.collect();
        assert_eq!(ints(batches.unwrap()), [[1], [2]]);
        assert_requests(&server, &[FIRST, FIRST, NULL, NULL, COUNT, COUNT]);
    }

    #[test]
    fn nothing_follows_the_end() {
        let server = Server::start([
            rows(&[(1, Some(1))]),
            rows(&[]),
            count(1),
            rows(&[(2, None)]),
        ]);
        let query = query().select(INT);
        let client = server.client();
        let mut batches = client.fetch_batched(&query, LONG).batch_size(3);
        assert!(batches.next().is_some());
        for _ in 0..3 {
            assert!(batches.next().is_none());
        }
        assert_eq!(server.requests().len(), 3);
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
            count(2),
        ]);
        let query = query()
            // Contains the key as well.
            .select((INT.required(), (TEXT, SIZE)))
            .filter(SIZE.gt(0).or(TEXT.is_null()))
            .filter(SIZE.ne(5));
        let client = server.client();
        let batches = client.fetch_batched(&query, SIZE).batch_size(2);
        let rows: Vec<_> = batches.flat_map(Result::unwrap).collect();
        assert_eq!(values(&rows, INT), [1, 2]);
        assert_eq!(values(&rows, TEXT), [Some("a"), None]);
        assert_eq!(values(&rows, SIZE), [Some(1), Some(2)]);
        let end = "FROM test.table WHERE ((\"size\" > 0) OR (text IS NULL)) AND (\"size\" <> 5)";
        let start = format!("SELECT TOP 2 int, text, \"size\", \"size\" {end} AND");
        let requests = server.requests();
        let requests: Vec<_> = requests.iter().map(|request| request.adql()).collect();
        assert_eq!(
            requests,
            [
                format!("{start} (\"size\" IS NOT NULL) ORDER BY \"size\""),
                format!("{start} (\"size\" > 1) ORDER BY \"size\""),
                format!("{start} (\"size\" IS NULL)"),
                format!("SELECT COUNT(*) {end}"),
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
    fn impossible_batch_sizes_are_rejected() {
        for size in [0, 50_001] {
            let server = Server::start([rows(&[(1, Some(1))]), rows(&[]), count(1)]);
            let query = query().select(INT.required());
            let mut batches = server.client().fetch_batched(&query, LONG).batch_size(size);
            let error = batches.next().unwrap().unwrap_err();
            assert_eq!(
                error.to_string(),
                format!(
                    "invalid query: the size of a batch has to be between 1 and 50000, not {size}"
                )
            );
            assert!(batches.next().is_none());
            // Nothing was sent until the size was corrected.
            let batches: Result<Vec<_>, _> = batches.batch_size(50_000).collect();
            assert_eq!(ints(batches.unwrap()), [[1]]);
            assert_requests(
                &server,
                &["50000 long IS NOT NULL", "50000 long IS NULL", COUNT],
            );
        }
    }

    #[test]
    fn integers_of_every_size_can_be_the_key() {
        fn check<K>(key: Column<K>, name: &str)
        where
            K: ColumnSpec<Table = TestTable, Value: crate::Integer>,
        {
            let query = query().select(INT);
            let batches = query.fetch_batched(key);
            assert_eq!(batches.key, name);
        }
        check(LONG, "long");
        check(INT, "int");
        check(SHORT, "short");
        check(BYTE, "byte");
    }

    #[test]
    fn a_loop_can_contain_the_whole_query() {
        let server = Server::start([rows(&[(1, Some(1))]), rows(&[]), count(1)]);
        let mut found = Vec::new();
        for batch in server
            .client()
            .fetch_batched(&query().select(INT.required()).top(5), LONG)
        {
            found.extend(batch.unwrap());
        }
        assert_eq!(values(&found, INT), [1]);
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
        for part in ["Column(\"int\")", "key: \"long\"", "Some(5)", "First"] {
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
        if adql == "SELECT COUNT(*) FROM test.table" {
            return count(table.len() as i64);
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
                                found.extend(values(&batch, INT));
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
}
