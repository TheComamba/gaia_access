use std::fmt;

/// Everything that can go wrong when querying the archive.
#[derive(Debug)]
#[non_exhaustive]
pub enum Error {
    /// The query cannot be expressed in ADQL, for example because a threshold is `NaN`. It was not sent.
    InvalidQuery(String),
    /// The archive could not be reached, or the connection failed.
    Http(HttpError),
    /// The archive answered with an error.
    Service {
        /// The HTTP status code.
        status: u16,
        /// The archive's own explanation.
        message: String,
    },
    /// The result is incomplete, because it reached the largest number of rows the archive returns.
    Truncated {
        /// The number of rows at which the archive stops.
        limit: usize,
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
                "the result is incomplete, because the archive returns at most {limit} rows"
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
pub struct HttpError(ureq::Error);

impl fmt::Display for HttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl std::error::Error for HttpError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.0.source()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_describe_themselves() {
        let cases = [
            (Error::InvalidQuery("NaN".into()), "invalid query: NaN"),
            (
                Error::Http(HttpError(ureq::Error::HostNotFound)),
                "the request to the archive failed: host not found",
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
                "the result is incomplete, because the archive returns at most 50000 rows",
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
    fn errors_can_be_passed_on_across_threads() {
        fn check<E: std::error::Error + Send + Sync + 'static>() {}
        check::<Error>();
        check::<HttpError>();
    }

    #[test]
    fn sources_do_not_repeat_the_message() {
        use std::error::Error as _;

        let io = std::io::Error::other("connection reset");
        let error = Error::Http(HttpError(ureq::Error::Io(io)));
        assert!(error.to_string().contains("connection reset"));
        // Error reports print the message of an error followed by those of its sources.
        let source = error.source().map(ToString::to_string);
        assert!(!source.is_some_and(|source| error.to_string().contains(&source)));

        assert!(Error::InvalidQuery("NaN".into()).source().is_none());
    }
}
