use std::{fmt, time::Duration};

/// Everything that can go wrong when querying the archive.
#[derive(Debug)]
#[non_exhaustive]
pub enum Error {
    /// The query cannot be expressed in ADQL, for example because a threshold is `NaN`, or the
    /// [size of the batches](crate::Batches::batch_size) is not possible. It was not sent.
    InvalidQuery(String),
    /// The archive could not be reached, the connection failed, or the answer exceeded a limit of the
    /// [`Client`](crate::Client): its [timeout](crate::Client::timeout) or its
    /// [maximum size](crate::Client::max_response_size).
    Http(HttpError),
    /// The archive answered with an error.
    Service {
        /// The HTTP status code.
        status: u16,
        /// The archive's own explanation. If there is none, the text of its answer.
        message: String,
    },
    /// The result is incomplete, because it reached the largest number of rows the archive returns.
    ///
    /// Use [`Client::fetch_batched`](crate::Client::fetch_batched) for larger results. If the error comes from there,
    /// too many rows have the same key or none: use another key.
    Truncated {
        /// The number of rows at which the result stops: 50,000, or a smaller
        /// [size of the batches](crate::Batches::batch_size).
        limit: usize,
    },
    /// A download in batches is incomplete: it ended, but the archive [counts](crate::Client::count) more rows.
    ///
    /// This happens if the server returns fewer rows per request than expected. Start again with a smaller
    /// [size of the batches](crate::Batches::batch_size).
    Incomplete {
        /// The number of rows that the archive counts, at most the query's [`top`](crate::Query::top).
        expected: u64,
        /// The number of rows that were returned.
        received: u64,
    },
    /// The archive's answer does not have the expected structure.
    InvalidResponse(String),
    /// A value does not fit the type of its column.
    Decode {
        /// The name of the column, as written in ADQL.
        column: String,
        /// What is wrong with the value.
        message: String,
    },
}

impl Error {
    /// Whether the archive did not accept or finish the request, probably because it has too much to do: "Request
    /// Timeout", "Too Many Requests" and "Service Unavailable".
    pub(crate) fn is_busy(&self) -> bool {
        matches!(
            self,
            Error::Service {
                status: 408 | 429 | 503,
                ..
            }
        )
    }

    /// Whether the same request with the same settings would fail again.
    pub(crate) fn is_permanent(&self) -> bool {
        match self {
            Error::InvalidQuery(_)
            | Error::Truncated { .. }
            | Error::Incomplete { .. }
            | Error::Decode { .. } => true,
            Error::Http(error) => error.is_too_large(),
            // Redirects and rejected requests, except for "Request Timeout" and "Too Many Requests".
            Error::Service { status, .. } => {
                (300..500).contains(status) && !matches!(status, 408 | 429)
            }
            // This can be the page of a proxy, or an answer that was cut off.
            Error::InvalidResponse(_) => false,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::InvalidQuery(message) => write!(f, "invalid query: {message}"),
            Error::Http(error) => write!(f, "the request to the archive failed: {error}"),
            Error::Service { status, message } => {
                write!(
                    f,
                    "the archive answered with HTTP status {status}: {message}"
                )
            }
            Error::Truncated { limit } => write!(
                f,
                "the result is incomplete, because the archive returns at most {limit} rows per request \
                 (fetch_batched returns more, unless that many rows have the same key or none)"
            ),
            Error::Incomplete { expected, received } => write!(
                f,
                "the result is incomplete, because the archive returned only {received} of {expected} rows \
                 (a smaller batch_size can help)"
            ),
            Error::InvalidResponse(message) => {
                write!(f, "cannot read the archive's answer: {message}")
            }
            Error::Decode { column, message } => {
                write!(f, "cannot read a value of column {column}: {message}")
            }
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            // The message of the HttpError itself is already part of this error's message.
            Error::Http(error) => std::error::Error::source(error),
            _ => None,
        }
    }
}

/// A failed HTTP request.
///
/// The type is opaque, so that the HTTP crate can change without breaking users of this crate.
#[derive(Debug)]
pub struct HttpError(Failure);

#[derive(Debug)]
enum Failure {
    ConnectTimeout,
    Timeout(Duration),
    TooLarge(u64),
    Other(ureq::Error),
}

impl HttpError {
    /// `timeout` is the one of the whole request.
    pub(crate) fn new(error: ureq::Error, timeout: Duration) -> Self {
        // ureq's own messages for these are hard to understand without knowing its settings.
        HttpError(match error {
            ureq::Error::Timeout(ureq::Timeout::Connect) => Failure::ConnectTimeout,
            ureq::Error::Timeout(_) => Failure::Timeout(timeout),
            ureq::Error::BodyExceedsLimit(limit) => Failure::TooLarge(limit),
            other => Failure::Other(other),
        })
    }

    /// There was no complete answer within the [timeout](crate::Client::timeout), or connecting took too long.
    /// Repeating the request can help, and so can a longer timeout or fewer rows per request.
    pub fn is_timeout(&self) -> bool {
        matches!(self.0, Failure::ConnectTimeout | Failure::Timeout(_))
    }

    /// The answer exceeds the [maximum size](crate::Client::max_response_size). Repeating the same request does not
    /// help, but a higher limit or fewer rows per request do.
    pub fn is_too_large(&self) -> bool {
        matches!(self.0, Failure::TooLarge(_))
    }
}

impl fmt::Display for HttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Failure::ConnectTimeout => f.write_str("connecting took too long"),
            Failure::Timeout(timeout) => write!(
                f,
                "there was no complete answer within the client's timeout of {timeout:?}"
            ),
            Failure::TooLarge(limit) => write!(
                f,
                "the answer is larger than the client's maximum response size of {limit} bytes"
            ),
            Failure::Other(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for HttpError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match &self.0 {
            Failure::Other(error) => error.source(),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn http(error: ureq::Error) -> Error {
        Error::Http(HttpError::new(error, Duration::from_secs(60)))
    }

    #[test]
    fn errors_describe_themselves() {
        let cases = [
            (Error::InvalidQuery("NaN".into()), "invalid query: NaN"),
            (
                http(ureq::Error::HostNotFound),
                "the request to the archive failed: host not found",
            ),
            (
                http(ureq::Error::Timeout(ureq::Timeout::Connect)),
                "the request to the archive failed: connecting took too long",
            ),
            (
                http(ureq::Error::Timeout(ureq::Timeout::Global)),
                "the request to the archive failed: there was no complete answer within the client's timeout of 60s",
            ),
            (
                http(ureq::Error::BodyExceedsLimit(5)),
                "the request to the archive failed: the answer is larger than the client's maximum response size of \
                 5 bytes",
            ),
            (
                Error::Service {
                    status: 400,
                    message: "Unknown column".into(),
                },
                "the archive answered with HTTP status 400: Unknown column",
            ),
            (
                Error::Truncated { limit: 50_000 },
                "the result is incomplete, because the archive returns at most 50000 rows per request (fetch_batched \
                 returns more, unless that many rows have the same key or none)",
            ),
            (
                Error::Incomplete {
                    expected: 5,
                    received: 3,
                },
                "the result is incomplete, because the archive returned only 3 of 5 rows (a smaller batch_size can help)",
            ),
            (
                Error::InvalidResponse("no data".into()),
                "cannot read the archive's answer: no data",
            ),
            (
                Error::Decode {
                    column: "ra".into(),
                    message: "unexpected null".into(),
                },
                "cannot read a value of column ra: unexpected null",
            ),
        ];
        for (error, expected) in cases {
            assert_eq!(error.to_string(), expected);
        }
    }

    #[test]
    fn the_limits_of_the_client_can_be_told_apart() {
        use ureq::Timeout::*;

        for (error, is_timeout, is_too_large) in [
            (ureq::Error::Timeout(Connect), true, false),
            (ureq::Error::Timeout(Global), true, false),
            (ureq::Error::BodyExceedsLimit(5), false, true),
            (ureq::Error::HostNotFound, false, false),
        ] {
            let error = HttpError::new(error, Duration::from_secs(60));
            assert_eq!(error.is_timeout(), is_timeout, "{error}");
            assert_eq!(error.is_too_large(), is_too_large, "{error}");
        }
    }

    #[test]
    fn only_errors_that_can_go_away_are_temporary() {
        let service = |status| Error::Service {
            status,
            message: String::new(),
        };
        for error in [
            Error::InvalidQuery(String::new()),
            Error::Truncated { limit: 5 },
            Error::Incomplete {
                expected: 5,
                received: 3,
            },
            Error::Decode {
                column: String::new(),
                message: String::new(),
            },
            http(ureq::Error::BodyExceedsLimit(5)),
            service(301),
            service(400),
            service(404),
        ] {
            assert!(error.is_permanent(), "{error:?}");
        }
        for error in [
            Error::InvalidResponse(String::new()),
            http(ureq::Error::Timeout(ureq::Timeout::Global)),
            http(ureq::Error::HostNotFound),
            service(200),
            service(408),
            service(429),
            service(500),
            service(503),
        ] {
            assert!(!error.is_permanent(), "{error:?}");
        }
    }

    #[test]
    fn errors_can_be_passed_on_across_threads() {
        fn check<E: std::error::Error + Send + Sync + 'static>() {}
        check::<Error>();
        check::<HttpError>();
    }

    #[test]
    fn sources_do_not_repeat_the_message() {
        use std::error::Error as _;

        let io = std::io::Error::other("connection reset");
        let error = http(ureq::Error::Io(io));
        assert!(error.to_string().contains("connection reset"));
        // Error reports print the message of an error followed by those of its sources.
        let source = error.source().map(ToString::to_string);
        assert!(!source.is_some_and(|source| error.to_string().contains(&source)));

        assert!(Error::InvalidQuery("NaN".into()).source().is_none());
    }
}
