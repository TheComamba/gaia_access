use std::{io::Read, thread::sleep, time::Duration};

use ureq::http::header::LOCATION;

use crate::{
    Batches, Column, ColumnSpec, Error, HttpError, Integer, Query, Row, Selection, Table,
    UntypedRows,
    explanation::{explanation, summary},
    response::Response,
};

const ENDPOINT: &str = "https://gea.esac.esa.int/tap-server/tap/sync";

/// A request waits in the archive's queue, runs there, and is then downloaded. Sorting 50,000 rows alone was seen to
/// take 16 s.
const TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// 50,000 rows with all columns of `gaia_source` stay well below this.
const MAX_RESPONSE_SIZE: usize = 500_000_000;

/// Reports an unreachable archive long before the timeout of the whole request.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

/// The archive cuts off every result at this number of rows and does not say so.
pub(crate) const ROW_LIMIT: usize = 50_000;

/// Sends queries to the archive, with settings that can be changed.
///
/// [`Query::fetch`] does the same with default settings.
///
/// ```no_run
/// # include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/doc_tables.rs"));
/// # fn main() -> Result<(), gaia_access::Error> {
/// use std::time::Duration;
///
/// use gaia_access::Client;
/// use gaia_source as gs;
///
/// let client = Client::new().timeout(Duration::from_secs(60));
/// let query = gs::query()
///     .select((gs::DESIGNATION.required(), gs::TEFF_GSPPHOT))
///     .top(3);
/// for star in client.fetch(&query)? {
///     println!("{}: {:?}", star.get(gs::DESIGNATION), star.get(gs::TEFF_GSPPHOT));
/// }
/// # Ok(())
/// # }
/// ```
///
/// Requests use the proxy that the environment variables `ALL_PROXY`, `HTTPS_PROXY` and `HTTP_PROXY` name, unless
/// `NO_PROXY` excludes it. Redirects are not followed, but reported as [`Error::Service`].
#[derive(Clone, Debug)]
#[must_use = "a client does nothing until it fetches something"]
pub struct Client {
    endpoint: String,
    timeout: Duration,
    max_response_size: usize,
    /// How often to repeat a request that the archive was too busy to answer.
    retries: u32,
    retry_delay: Duration,
}

impl Client {
    /// Creates a client with default settings.
    pub fn new() -> Self {
        Client {
            endpoint: ENDPOINT.to_string(),
            timeout: TIMEOUT,
            max_response_size: MAX_RESPONSE_SIZE,
            retries: 0,
            retry_delay: Duration::ZERO,
        }
    }

    /// The URL that queries are sent to, `https://gea.esac.esa.int/tap-server/tap/sync` by default.
    ///
    /// It has to behave like the archive. In particular, [`Error::Truncated`] relies on a limit of 50,000 rows: if
    /// another server stops at fewer rows, only [`fetch_batched`](Client::fetch_batched) notices it.
    pub fn endpoint(mut self, url: impl Into<String>) -> Self {
        self.endpoint = url.into();
        self
    }

    /// How long a request may take in total, from connecting to the last byte of the answer. The default is 10
    /// minutes.
    ///
    /// Connecting may not take more than 30 seconds of it. Use [`Duration::MAX`] to wait forever otherwise.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// The largest answer to accept, in bytes. The default is 500,000,000.
    ///
    /// This protects against running out of memory. The answer is held in memory as a whole, and takes several times
    /// its size while it is decoded. The default is enough for 50,000 rows with all columns of `gaia_source`, but not
    /// for as many rows with long arrays, such as spectra. Requesting fewer rows at a time is then often better than
    /// a higher limit, for example with [`Batches::batch_size`].
    pub fn max_response_size(mut self, bytes: usize) -> Self {
        self.max_response_size = bytes;
        self
    }

    /// Repeats a request up to `retries` times while the archive is too busy to answer it, and waits for `delay` before
    /// each repetition. By default, nothing is repeated.
    ///
    /// The archive is often overloaded for minutes, and then answers with HTTP status 503. Repeating the request after
    /// about 20 seconds usually works:
    ///
    /// ```
    /// use std::time::Duration;
    ///
    /// use gaia_access::Client;
    ///
    /// let client = Client::new().retry(10, Duration::from_secs(20));
    /// ```
    ///
    /// Only the statuses 503, 429 ("Too Many Requests") and 408 ("Request Timeout") are repeated. All other errors are
    /// returned at once, and so is the last of these when no repetition is left.
    ///
    /// The archive answers with 408 when it stops a query that takes too long. This happens when it is busy, but also
    /// when a query is too slow in general. Such a query is then repeated in vain, which can take long. Exceeding the
    /// [timeout](Client::timeout) of the client is a different error, which is not repeated.
    ///
    /// The number applies to each request, so every batch of [`fetch_batched`](Client::fetch_batched) can be repeated
    /// this often. The [timeout](Client::timeout) applies to each repetition and does not include the delay.
    pub fn retry(mut self, retries: u32, delay: Duration) -> Self {
        self.retries = retries;
        self.retry_delay = delay;
        self
    }

    /// Sends the query and returns all rows of the result.
    ///
    /// The archive returns at most 50,000 rows and does not report that it left some out. If a result has that many
    /// rows, a second request [counts](Client::count) them, unless the query asks for at most 50,000 with
    /// [`top`](Query::top). If there are more, the result is an [`Error::Truncated`]. If counting fails, its error is
    /// returned. Use [`fetch_batched`](Client::fetch_batched) for larger results.
    pub fn fetch<T: Table, S: Selection<T>>(
        &self,
        query: &Query<T, S>,
    ) -> Result<Vec<Row<S>>, Error> {
        let response = self.send(&query.to_adql()?)?;
        let received = response.row_count();
        if received >= ROW_LIMIT
            && query.top.is_none_or(|rows| rows > ROW_LIMIT)
            && self.count(query)? > received as u64
        {
            return Err(Error::Truncated { limit: ROW_LIMIT });
        }
        let rows = response.into_values(&query.selection)?;
        Ok(rows.into_iter().map(Row::new).collect())
    }

    /// Downloads results of any size, in batches of up to 50,000 rows. [`Batches::batch_size`] makes them smaller.
    ///
    /// The iterator sends a request for each batch, so memory use stays bounded, and the download can be stopped at
    /// any time. It can also go on after an error, see [`Batches`].
    ///
    /// At the end, one more request [counts](Client::count) the rows of the query, unless [`top`](Query::top) was
    /// reached. If the archive left out any, the last item is an [`Error::Incomplete`].
    ///
    /// ```no_run
    /// # include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/doc_tables.rs"));
    /// # fn main() -> Result<(), gaia_access::Error> {
    /// use gaia_access::Client;
    /// use gaia_source as gs;
    ///
    /// let client = Client::new();
    /// let query = gs::query()
    ///     .select((gs::SOURCE_ID.required(), gs::RA.required()))
    ///     .filter(gs::PHOT_G_MEAN_MAG.lt(11.0));
    /// for batch in client.fetch_batched(&query, gs::SOURCE_ID) {
    ///     for star in batch? {
    ///         println!("{}: {}", star.get(gs::SOURCE_ID), star.get(gs::RA));
    ///     }
    /// }
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # The key
    ///
    /// Every request sorts the rows by the column `key` and continues after the last one. The key does not have to be
    /// selected. Values can repeat or be null, but if 50,000 rows or more share a value, or have none, the result is
    /// an [`Error::Truncated`]. The best key is a column that identifies a row, such as `source_id`. A column without
    /// an index in the archive can make every request slow.
    ///
    /// [`top`](Query::top) limits the total number of rows. The returned rows are those with the smallest keys.
    ///
    /// Only columns of [integers](Integer) can be the key:
    ///
    /// ```compile_fail,E0277
    /// # include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/doc_tables.rs"));
    /// # fn main() {
    /// # use gaia_source as gs;
    /// # use gaia_access::Client;
    ///
    /// let query = gs::query().select(gs::RA);
    /// Client::new().fetch_batched(&query, gs::RA);
    /// # }
    /// ```
    pub fn fetch_batched<T: Table, S: Selection<T>, K>(
        &self,
        query: &Query<T, S>,
        key: Column<K>,
    ) -> Batches<T, S>
    where
        K: ColumnSpec<Table = T, Value: Integer>,
    {
        Batches::new(self.clone(), query.clone(), key.name())
    }

    /// Asks the archive how many rows the query has, without downloading them.
    ///
    /// This is the number of rows that [`fetch_batched`](Client::fetch_batched) returns, so it is at most the query's
    /// [`top`](Query::top). It is not limited to 50,000. The query does not need a selection.
    ///
    /// ```no_run
    /// # include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/doc_tables.rs"));
    /// # fn main() -> Result<(), gaia_access::Error> {
    /// use gaia_access::Client;
    /// use gaia_source as gs;
    ///
    /// let query = gs::query().filter(gs::PHOT_G_MEAN_MAG.lt(11.0));
    /// println!("{} bright stars", Client::new().count(&query)?);
    /// # Ok(())
    /// # }
    /// ```
    pub fn count<T: Table, S>(&self, query: &Query<T, S>) -> Result<u64, Error> {
        let counting = query.counting();
        let rows = self
            .send(&counting.to_adql()?)?
            .into_values(&counting.selection)?;
        let [count] = rows.as_slice() else {
            return Err(Error::InvalidResponse(format!(
                "expected a single number of rows, found {}",
                rows.len()
            )));
        };
        let count = u64::try_from(*count)
            .map_err(|_| Error::InvalidResponse(format!("{count} is not a number of rows")))?;
        Ok(query.top.map_or(count, |top| count.min(top as u64)))
    }

    /// Sends a query written in ADQL. This is for everything that [`Query`] cannot express, such as joins, sky regions
    /// and aggregates. To count rows, there is [`count`](Client::count).
    ///
    /// ```no_run
    /// use gaia_access::{Client, UntypedValue};
    ///
    /// let result = Client::new().fetch_adql(
    ///     "SELECT MAX(parallax) AS largest FROM gaiadr3.gaia_source WHERE phot_g_mean_mag < 5",
    /// )?;
    /// assert_eq!(result.columns, ["largest"]);
    /// if let UntypedValue::Float(parallax) = result.rows[0][0] {
    ///     println!("The closest bright star has a parallax of {parallax} mas");
    /// }
    /// # Ok::<(), gaia_access::Error>(())
    /// ```
    ///
    /// The archive returns at most 50,000 rows and does not report that it left some out. A result with that many rows
    /// is always an [`Error::Truncated`], even if the query contains `TOP 50000`, because this method does not
    /// interpret the query. Ask for at most `TOP 49999`. If [`Query`] can express the query, use
    /// [`fetch_batched`](Client::fetch_batched) for larger results.
    pub fn fetch_adql(&self, adql: &str) -> Result<UntypedRows, Error> {
        let response = self.send(adql)?;
        if response.row_count() >= ROW_LIMIT {
            return Err(Error::Truncated { limit: ROW_LIMIT });
        }
        response.into_untyped_rows()
    }

    /// Sends a request, and repeats it as set by [`retry`](Client::retry). The result can be truncated.
    pub(crate) fn send(&self, adql: &str) -> Result<Response, Error> {
        for _ in 0..self.retries {
            match self.send_once(adql) {
                Err(error) if error.is_busy() => sleep(self.retry_delay),
                result => return result,
            }
        }
        self.send_once(adql)
    }

    fn send_once(&self, adql: &str) -> Result<Response, Error> {
        let http_error = |error| Error::Http(HttpError::new(error, self.timeout));
        let config = ureq::post(&self.endpoint).config();
        // The unit tests only use a local server, which a proxy cannot reach.
        #[cfg(test)]
        let config = config.proxy(None);
        let mut response = config
            .timeout_global(Some(self.timeout))
            .timeout_connect(Some(CONNECT_TIMEOUT))
            // The body of an error contains the explanation.
            .http_status_as_error(false)
            // ureq would follow most redirects without the query.
            .max_redirects(0)
            .build()
            .send_form([
                ("REQUEST", "doQuery"),
                ("LANG", "ADQL"),
                ("FORMAT", "json"),
                ("QUERY", adql),
            ])
            .map_err(http_error)?;

        let mut body = Vec::new();
        let complete = response
            .body_mut()
            .with_config()
            .limit(self.max_response_size as u64)
            .reader()
            .read_to_end(&mut body);

        let status = response.status();
        if status.is_redirection() {
            let target = response.headers().get(LOCATION);
            let target = target.map_or("an unknown address".into(), |url| {
                String::from_utf8_lossy(url.as_bytes())
            });
            return Err(Error::Service {
                status: status.as_u16(),
                message: format!("redirects are not followed, this one leads to {target}"),
            });
        }
        if !status.is_success() {
            // What arrived of an incomplete body is still more useful than why it is incomplete.
            let document = String::from_utf8_lossy(&body);
            return Err(Error::Service {
                status: status.as_u16(),
                message: explanation(&document)
                    .or_else(|| summary(&document))
                    .unwrap_or_else(|| "no explanation was given".to_string()),
            });
        }

        complete.map_err(|error| http_error(error.into()))?;
        let json = String::from_utf8(body)
            .map_err(|error| Error::InvalidResponse(error.utf8_error().to_string()))?;
        // TAP services may report errors with a status of success, and proxies answer with pages of their own.
        if json.trim_start().starts_with('<') {
            return Err(match explanation(&json) {
                Some(message) => Error::Service {
                    status: status.as_u16(),
                    message,
                },
                None => Error::InvalidResponse(format!(
                    "expected JSON, found a document with the text {:?}",
                    summary(&json).unwrap_or_default()
                )),
            });
        }
        Response::parse(&json)
    }
}

impl Default for Client {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;
    use crate::{
        UntypedValue,
        test_server::{Answer, Server},
        test_table::*,
    };

    /// An answer of the archive with HTTP status 400, as recorded in January 2027.
    const REJECTED: &str = r#"<VOTABLE version="1.2" xmlns="http://www.ivoa.net/xml/VOTable/v1.2">
<RESOURCE type="results">
<INFO name="QUERY_STATUS" value="ERROR">
Cannot parse query 'SELECT nonsense FROM gaiadr4.gaia_source WHERE designation = '&lt;é> &amp; ]]>'' for job '10977030-05b7-11f2-97d3-bc97e148b76b-O': 1 unresolved identifiers: nonsense [l.1 c.8 - l.1 c.16] !
 - Unknown column "nonsense" !
</INFO>
<INFO name="HttpErrorCode" value="400"/>
<INFO name="Action" value="Handling request"/>
</RESOURCE>
</VOTABLE>
"#;

    const REJECTED_MESSAGE: &str = r#"Cannot parse query 'SELECT nonsense FROM gaiadr4.gaia_source WHERE designation = '<é> & ]]>'' for job '10977030-05b7-11f2-97d3-bc97e148b76b-O': 1 unresolved identifiers: nonsense [l.1 c.8 - l.1 c.16] !
 - Unknown column "nonsense" !"#;

    /// An answer of the archive with HTTP status 503, as recorded in January 2027. Most of its style sheet is left out.
    const OVERLOADED: &str = r#"<html>
<head>
<meta http-equiv="Content-Type" content="text/html; charset=UTF-8" />
<style type="text/css">
body { background-color: white; color: black; }
</style>
<title>SERVICE ERROR</title>
</head>
<body>
<h1 style="text-align: center; background-color:red; color: white; font-weight: bold;">SERVICE ERROR - 503</h1>
<h2>Description</h2>
<ul>
<li><b>Action: </b>Handling request</li>
<li><b>Message: </b>Server overloaded: synchronous job rejected due to maximum number of synchronous queued jobs (150) reached. Please, try again later.</li>
</ul>
</body>
</html>
"#;

    /// Sends a query for a single column to a server that gives this answer.
    fn fetch_from(answer: Answer) -> Result<Vec<Row<Column<Long>>>, Error> {
        let server = Server::start([answer]);
        server.client().fetch(&query().select(LONG))
    }

    #[track_caller]
    fn assert_service_error<R: std::fmt::Debug>(
        result: Result<R, Error>,
        expected_status: u16,
        expected_message: &str,
    ) {
        match result {
            Err(Error::Service { status, message }) => {
                assert_eq!(status, expected_status);
                assert_eq!(message, expected_message);
            }
            other => panic!("{other:?}"),
        }
    }

    #[track_caller]
    fn assert_http_error<R: std::fmt::Debug>(result: Result<R, Error>, expected: &str) {
        match result {
            Err(Error::Http(error)) => {
                assert!(error.to_string().contains(expected), "{error}")
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_query_returns_typed_rows() {
        let server = Server::start([Answer::new(
            200,
            r#"{"metadata":
[
{"name": "long", "datatype": "long", "xtype": null, "arraysize": null, "description": null, "unit": null, "ucd": null, "utype": null},
{"name": "text", "datatype": "char", "xtype": null, "arraysize": "*", "description": "a", "unit": null, "ucd": "meta.id", "utype": null}
],
"data":
[
[54084976970554113,"é"],
[1,null]
]
}"#,
        )]);
        let rows = server
            .client()
            .fetch(&query().select((LONG.required(), TEXT)));
        let rows = rows.unwrap();
        assert_eq!(values(&rows, LONG), [54084976970554113, 1]);
        assert_eq!(values(&rows, TEXT), [Some("é"), None]);
    }

    #[test]
    fn a_query_is_sent_as_a_form() {
        let server = Server::start([Answer::longs([])]);
        // Includes everything with a special meaning in a form, and a quote, which ADQL doubles.
        let query = query()
            .select(LONG)
            .filter(TEXT.eq("a+b & c=d%20 'é' \"\n;?#"));
        server.client().fetch(&query).unwrap();

        let requests = server.requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].method, "POST");
        assert_eq!(requests[0].path, "/tap/sync");
        let adql = "SELECT long FROM test.table WHERE (text = 'a+b & c=d%20 ''é'' \"\n;?#')";
        let parameters = [
            ("REQUEST", "doQuery"),
            ("LANG", "ADQL"),
            ("FORMAT", "json"),
            ("QUERY", adql),
        ];
        assert_eq!(
            requests[0].form,
            parameters.map(|(name, value)| (name.to_string(), value.to_string()))
        );
        let content_type = ("content-type", "application/x-www-form-urlencoded");
        assert!(
            requests[0]
                .headers
                .iter()
                .any(|(name, value)| (name.as_str(), value.as_str()) == content_type),
            "{:?}",
            requests[0].headers
        );
    }

    #[test]
    fn an_invalid_query_is_not_sent() {
        let server = Server::start([Answer::longs([1])]);
        let query = query().select(LONG).filter(DOUBLE.lt(f64::NAN));
        let result = server.client().fetch(&query);
        assert!(matches!(result, Err(Error::InvalidQuery(_))));
        assert!(server.requests().is_empty());
    }

    #[test]
    fn a_client_can_send_several_queries() {
        let server = Server::start([
            Answer::longs([1]),
            Answer::new(503, OVERLOADED),
            Answer::longs([2]),
        ]);
        let client = server.client();
        let query = query().select(LONG.required());
        assert_eq!(values(&client.fetch(&query).unwrap(), LONG), [1]);
        assert!(client.fetch(&query).is_err());
        assert_eq!(values(&client.fetch(&query).unwrap(), LONG), [2]);
        assert_eq!(server.requests().len(), 3);
    }

    #[test]
    fn requests_are_repeated_while_the_archive_is_busy() {
        let server = Server::start([
            Answer::new(503, OVERLOADED),
            Answer::new(429, ""),
            Answer::longs([1]),
            // The next request can be repeated as often again.
            Answer::new(408, "Job timeout/aborted."),
            Answer::new(503, OVERLOADED),
            Answer::longs([2]),
        ]);
        let client = server.client().retry(2, Duration::from_millis(50));
        let start = Instant::now();
        let query = query().select(LONG.required());
        assert_eq!(values(&client.fetch(&query).unwrap(), LONG), [1]);
        assert!(start.elapsed() >= Duration::from_millis(100));
        let rows = client.fetch_adql("SELECT long FROM test.table").unwrap();
        assert_eq!(rows.rows, [[UntypedValue::Integer(2)]]);

        let requests = server.requests();
        assert_eq!(requests.len(), 6);
        assert!(
            requests
                .iter()
                .all(|request| request.adql() == "SELECT long FROM test.table")
        );
    }

    #[test]
    fn the_number_of_repetitions_is_limited() {
        for retries in [0, 2] {
            let server = Server::start([503; 4].map(|status| Answer::new(status, OVERLOADED)));
            let client = server.client().retry(retries, Duration::ZERO);
            let result = client.fetch(&query().select(LONG));
            assert!(matches!(result, Err(Error::Service { status: 503, .. })));
            assert_eq!(server.requests().len(), retries as usize + 1);
        }
    }

    #[test]
    fn other_errors_are_not_repeated() {
        for answer in [
            Answer::new(400, REJECTED),
            Answer::new(500, ""),
            Answer::new(200, "busy"),
            Answer::nothing(),
        ] {
            let server = Server::start([answer, Answer::longs([1])]);
            let client = server.client().retry(5, Duration::ZERO);
            assert!(client.fetch(&query().select(LONG)).is_err());
            assert_eq!(server.requests().len(), 1);
        }
    }

    #[test]
    fn a_rejected_query_is_explained() {
        let answer = || Answer::new(400, REJECTED);
        assert_service_error(fetch_from(answer()), 400, REJECTED_MESSAGE);
        let adql = Server::start([answer()]).client().fetch_adql("a");
        assert_service_error(adql, 400, REJECTED_MESSAGE);
    }

    #[test]
    fn an_overloaded_archive_is_explained() {
        assert_service_error(
            fetch_from(Answer::new(503, OVERLOADED)),
            503,
            "Server overloaded: synchronous job rejected due to maximum number of synchronous queued jobs (150) \
             reached. Please, try again later.",
        );
    }

    #[test]
    fn errors_without_a_known_form_are_explained_as_well_as_possible() {
        for (body, expected) in [
            ("", "no explanation was given"),
            ("<html></html>", "no explanation was given"),
            (
                "<html><body><h1>Bad Gateway</h1></body></html>",
                "Bad Gateway",
            ),
            ("out of memory\n", "out of memory"),
        ] {
            assert_service_error(fetch_from(Answer::new(502, body)), 502, expected);
        }
        let not_utf8 = Answer::new(500, b"caf\xe9".as_slice());
        assert_service_error(fetch_from(not_utf8), 500, "caf\u{fffd}");
    }

    #[test]
    fn an_error_whose_body_cannot_be_read_keeps_its_status() {
        let incomplete = |body| Answer::with_header(400, "Content-Length: 99999", body);
        assert_service_error(fetch_from(incomplete("")), 400, "no explanation was given");
        assert_service_error(fetch_from(incomplete(REJECTED)), 400, REJECTED_MESSAGE);

        let server = Server::start([incomplete(REJECTED).then_stall()]);
        let client = server.client().timeout(Duration::from_millis(500));
        let result = client.fetch(&query().select(LONG));
        assert_service_error(result, 400, REJECTED_MESSAGE);

        let server = Server::start([Answer::new(503, "abcdef")]);
        let client = server.client().max_response_size(3);
        assert_service_error(client.fetch(&query().select(LONG)), 503, "abc");
    }

    #[test]
    fn an_error_with_a_successful_status_is_recognised() {
        assert_service_error(
            fetch_from(Answer::new(200, REJECTED)),
            200,
            REJECTED_MESSAGE,
        );
        match fetch_from(Answer::new(
            200,
            "\n<html><body>Please log in</body></html>",
        )) {
            Err(Error::InvalidResponse(message)) => {
                assert!(message.contains("Please log in"), "{message}")
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn redirects_are_reported_instead_of_losing_the_query() {
        for status in [301, 302, 303, 307, 308] {
            let location = "Location: https://example.com/sync";
            let server = Server::start([
                Answer::with_header(status, &format!("Content-Length: 0\r\n{location}"), ""),
                Answer::longs([1]),
            ]);
            assert_service_error(
                server.client().fetch(&query().select(LONG)),
                status,
                "redirects are not followed, this one leads to https://example.com/sync",
            );
            assert_eq!(server.requests().len(), 1);
        }
    }

    #[test]
    fn a_result_that_reaches_the_row_limit_is_counted() {
        // Without a count, a request for it would fail.
        let fetch = |rows: i64, count: Option<i64>, top: Option<usize>| {
            let answers = [
                Some(Answer::longs(0..rows)),
                count.map(|count| Answer::longs([count])),
            ];
            let server = Server::start(answers.into_iter().flatten());
            let query = query().select(LONG.required());
            let query = match top {
                Some(top) => query.top(top),
                None => query,
            };
            server.client().fetch(&query)
        };
        for top in [None, Some(50_001)] {
            let result = fetch(50_000, Some(50_001), top);
            assert!(matches!(result, Err(Error::Truncated { limit: 50_000 })));
            let rows = fetch(50_000, Some(50_000), top).unwrap();
            assert!(values(&rows, LONG).into_iter().eq(0..50_000));
            // It is unknown whether the result is complete.
            assert!(matches!(fetch(50_000, None, top), Err(Error::Http(_))));
            assert_eq!(fetch(49_999, None, top).unwrap().len(), 49_999);
        }
        let rows = fetch(50_000, None, Some(50_000)).unwrap();
        assert_eq!(rows.len(), 50_000);
    }

    #[test]
    fn a_truncated_result_is_reported_before_its_values_are_read() {
        let result = Server::start([Answer::longs(0..50_000), Answer::longs([50_001])])
            .client()
            .fetch(&query().select(TEXT));
        assert!(matches!(result, Err(Error::Truncated { .. })));
    }

    #[test]
    fn counting_keeps_the_conditions_and_replaces_the_rest() {
        let server = Server::start([174_390, 174_390].map(|count| Answer::longs([count])));
        let client = server.client();
        let query = query()
            .filter(INT.eq(1).or(TEXT.is_null()))
            .filter(LONG.gt(2));
        assert_eq!(client.count(&query).unwrap(), 174_390);
        assert_eq!(client.count(&query.select((LONG, TEXT))).unwrap(), 174_390);
        for request in server.requests() {
            assert_eq!(
                request.adql(),
                "SELECT COUNT(*) FROM test.table WHERE ((int = 1) OR (text IS NULL)) AND (long > 2)"
            );
        }
    }

    #[test]
    fn a_count_is_limited_by_top() {
        for (top, expected) in [(0, 0), (4, 4), (5, 5), (6, 5)] {
            let server = Server::start([Answer::longs([5])]);
            let count = server.client().count(&query().top(top));
            assert_eq!(count.unwrap(), expected);
            // The archive would apply TOP to the single row with the count.
            let adql = "SELECT COUNT(*) FROM test.table";
            assert_eq!(server.requests()[0].adql(), adql);
        }
    }

    #[test]
    fn impossible_counts_are_errors() {
        for (answer, expected) in [
            (
                Answer::longs([]),
                "expected a single number of rows, found 0",
            ),
            (
                Answer::longs([1, 2]),
                "expected a single number of rows, found 2",
            ),
            (Answer::longs([-1]), "-1 is not a number of rows"),
            (
                Answer::table(1, "[null]"),
                "column COUNT(*): the value is null",
            ),
        ] {
            let error = Server::start([answer])
                .client()
                .count(&query())
                .unwrap_err();
            assert!(error.to_string().contains(expected), "{error}");
        }
        let invalid = query().filter(DOUBLE.lt(f64::NAN)).count();
        assert!(matches!(invalid, Err(Error::InvalidQuery(_))));
    }

    #[test]
    fn free_adql_is_truncated_even_with_top() {
        let fetch = |rows| {
            let server = Server::start([Answer::longs(0..rows)]);
            server.client().fetch_adql("SELECT TOP 50000 long FROM a")
        };
        assert!(matches!(
            fetch(50_000),
            Err(Error::Truncated { limit: 50_000 })
        ));
        assert_eq!(fetch(49_999).unwrap().rows.len(), 49_999);
    }

    #[test]
    fn free_adql_returns_names_and_values() {
        // Recorded in January 2027, except for the array.
        let server = Server::start([Answer::new(
            200,
            r#"{"metadata":
[
{"name": "COUNT_ALL", "datatype": "long", "xtype": null, "arraysize": null, "description": null, "unit": null, "ucd": null, "utype": null},
{"name": "My n", "datatype": "double", "xtype": null, "arraysize": null, "description": null, "unit": null, "ucd": null, "utype": null},
{"name": "related_sources", "datatype": "long", "xtype": null, "arraysize": "*", "description": null, "unit": null, "ucd": "meta.id.assoc", "utype": null},
{"name": "t", "datatype": "char", "xtype": null, "arraysize": "*", "description": null, "unit": null, "ucd": null, "utype": null}
],
"data":
[
[9223372036854775807,1.0E25,["198179514847888640"],"a"]
]
}"#,
        )]);
        let adql = "SELECT COUNT(*), 'a+b' AS t FROM a";
        let result = server.client().fetch_adql(adql).unwrap();
        assert_eq!(
            result.columns,
            ["COUNT_ALL", "My n", "related_sources", "t"]
        );
        assert_eq!(
            result.rows,
            [[
                UntypedValue::Integer(i64::MAX),
                UntypedValue::Float(1e25),
                UntypedValue::Array(vec![UntypedValue::Integer(198179514847888640)]),
                UntypedValue::Text("a".to_string()),
            ]]
        );
        let sent = ("QUERY".to_string(), adql.to_string());
        assert!(server.requests()[0].form.contains(&sent));
    }

    #[test]
    fn responses_over_ten_megabytes_are_read() {
        let text = "é".repeat(6_000_000);
        let json = format!(r#"{{"metadata": [{{}}], "data": [["{text}"]]}}"#);
        assert!(json.len() > 12_000_000);
        let server = Server::start([Answer::new(200, json)]);
        let rows = server.client().fetch(&query().select(TEXT.required()));
        assert!(values(&rows.unwrap(), TEXT) == [text]);
    }

    #[test]
    fn the_size_of_a_response_is_limited() {
        let json = r#"{"metadata": [{}], "data": [[1]]}"#;
        let fetch = |limit| {
            let server = Server::start([Answer::new(200, json)]);
            let client = server.client().max_response_size(limit);
            client.fetch(&query().select(LONG))
        };
        assert_eq!(values(&fetch(json.len()).unwrap(), LONG), [Some(1)]);
        assert_http_error(fetch(json.len() - 1), "maximum response size of 32 bytes");
    }

    #[test]
    fn chunked_answers_are_read() {
        // This is how the archive sends everything.
        let chunks = "15\r\n{\"metadata\": [{}], \"d\r\nc\r\nata\": [[1]]}\r\n0\r\n\r\n";
        let answer = |body: &str| Answer::with_header(200, "Transfer-Encoding: chunked", body);
        assert_eq!(
            values(&fetch_from(answer(chunks)).unwrap(), LONG),
            [Some(1)]
        );
        let incomplete = fetch_from(answer(&chunks[..chunks.len() - 5]));
        assert!(matches!(incomplete, Err(Error::Http(_))), "{incomplete:?}");
    }

    #[test]
    fn a_lost_connection_is_an_error() {
        assert_http_error(fetch_from(Answer::nothing()), "");
        let incomplete = Answer::with_header(200, "Content-Length: 99", r#"{"metadata": [{}]"#);
        assert_http_error(fetch_from(incomplete), "");
    }

    #[test]
    fn a_slow_answer_runs_into_the_timeout() {
        let incomplete = Answer::with_header(200, "Content-Length: 99", r#"{"metadata": [{}]"#);
        for answer in [Answer::nothing(), incomplete] {
            let server = Server::start([answer.then_stall()]);
            let client = server.client().timeout(Duration::from_millis(500));
            let start = Instant::now();
            let result = client.fetch(&query().select(LONG));
            // The upper limit leaves room for a busy computer.
            let limits = Duration::from_millis(500)..Duration::from_secs(20);
            assert!(limits.contains(&start.elapsed()));
            assert_http_error(result, "timeout of 500ms");
        }
    }

    #[test]
    fn the_timeout_can_be_infinite() {
        let server = Server::start([Answer::longs([1])]);
        let client = server.client().timeout(Duration::MAX);
        assert_eq!(
            values(&client.fetch(&query().select(LONG)).unwrap(), LONG),
            [Some(1)]
        );
    }

    #[test]
    fn a_refused_connection_is_an_error() {
        // Nothing listens on this reserved port. A free one could be taken by the server of another test.
        let client = Client::new().endpoint("http://127.0.0.1:1/");
        match client.fetch(&query().select(LONG)) {
            // The message is translated on some systems.
            Err(Error::Http(error)) => {
                assert!(
                    format!("{error:?}").contains("ConnectionRefused"),
                    "{error:?}"
                )
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn an_invalid_endpoint_is_an_error() {
        for url in ["", "no url", "/tap/sync"] {
            let result = Client::new().endpoint(url).fetch_adql("a");
            assert!(matches!(result, Err(Error::Http(_))), "{url}: {result:?}");
        }
    }

    #[test]
    fn unreadable_answers_are_errors() {
        for body in [b"".as_slice(), b"OK", b"{}", b"{\"data\": \"\xe9\"}"] {
            let result = fetch_from(Answer::new(200, body));
            assert!(
                matches!(result, Err(Error::InvalidResponse(_))),
                "{result:?}"
            );
        }
    }
}
