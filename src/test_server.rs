//! A local HTTP server that takes the place of the archive in the tests.

use std::{
    io::{self, BufRead, BufReader, Read, Write},
    iter,
    net::{SocketAddr, TcpListener, TcpStream},
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

use crate::Client;

/// Answers one request per connection and records it.
pub(crate) struct Server {
    address: SocketAddr,
    requests: Arc<Mutex<Vec<Request>>>,
}

impl Server {
    /// Gives prepared answers in order. Further requests are refused, so a test with too many requests fails instead of
    /// waiting.
    pub(crate) fn start(answers: impl IntoIterator<Item = Answer>) -> Self {
        let answers: Vec<_> = answers.into_iter().collect();
        Self::run(answers.into_iter().map(|answer| move |_: &str| answer))
    }

    /// Computes the answer to any number of requests from their ADQL.
    pub(crate) fn evaluating(answer: impl Fn(&str) -> Answer + Clone + Send + 'static) -> Self {
        Self::run(iter::repeat(answer))
    }

    fn run(answers: impl Iterator<Item = impl FnOnce(&str) -> Answer> + Send + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let recorded = requests.clone();
        // Nothing waits for the thread: it ends with the last answer, or with the process if a test sends less.
        thread::spawn(move || {
            for answer in answers {
                let (stream, _) = listener.accept().unwrap();
                let request = Request::read(&stream).unwrap();
                let answer = answer(request.adql());
                recorded.lock().unwrap().push(request);
                // The client hangs up early in some tests.
                let _ = answer.send(stream);
            }
        });
        Server { address, requests }
    }

    /// A client for this server. Its timeout only ends tests that would otherwise hang.
    pub(crate) fn client(&self) -> Client {
        Client::new()
            .endpoint(format!("http://{}/tap/sync", self.address))
            .timeout(Duration::from_secs(60))
    }

    /// All requests answered so far.
    pub(crate) fn requests(&self) -> Vec<Request> {
        self.requests.lock().unwrap().clone()
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Request {
    pub(crate) method: String,
    pub(crate) path: String,
    /// The names are in lower case.
    pub(crate) headers: Vec<(String, String)>,
    /// The decoded parameters of the body.
    pub(crate) form: Vec<(String, String)>,
}

impl Request {
    /// The query, or an empty text if there is none.
    pub(crate) fn adql(&self) -> &str {
        let query = self.form.iter().find(|(name, _)| name == "QUERY");
        query.map_or("", |(_, adql)| adql)
    }

    fn read(stream: &TcpStream) -> io::Result<Self> {
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let mut words = line.split(' ').map(str::to_string);
        let (method, path) = (words.next().unwrap(), words.next().unwrap());

        let mut headers = Vec::new();
        loop {
            let mut line = String::new();
            reader.read_line(&mut line)?;
            let Some((name, value)) = line.trim_end().split_once(": ") else {
                break;
            };
            headers.push((name.to_lowercase(), value.to_string()));
        }

        let length = headers.iter().find(|(name, _)| name == "content-length");
        let mut body = vec![0; length.map_or(0, |(_, length)| length.parse().unwrap())];
        reader.read_exact(&mut body)?;
        let form = String::from_utf8(body)
            .unwrap()
            .split('&')
            .filter_map(|parameter| parameter.split_once('='))
            .map(|(name, value)| (decode(name), decode(value)))
            .collect();
        Ok(Request {
            method,
            path,
            headers,
            form,
        })
    }
}

/// Decodes a value as defined for `application/x-www-form-urlencoded`.
fn decode(encoded: &str) -> String {
    let mut bytes = encoded.bytes();
    let mut decoded = Vec::new();
    while let Some(byte) = bytes.next() {
        decoded.push(match byte {
            b'+' => b' ',
            b'%' => {
                let mut digit = || char::from(bytes.next().unwrap()).to_digit(16).unwrap() as u8;
                digit() * 16 + digit()
            }
            other => other,
        });
    }
    String::from_utf8(decoded).unwrap()
}

/// What the server does with a request.
pub(crate) struct Answer {
    /// Everything that is sent, including the head.
    bytes: Vec<u8>,
    /// Keeps the connection open until the client closes it, or for a minute if it never does.
    stalls: bool,
}

impl Answer {
    pub(crate) fn new(status: u16, body: impl Into<Vec<u8>>) -> Self {
        let body = body.into();
        Self::with_header(status, &format!("Content-Length: {}", body.len()), body)
    }

    /// An answer whose only header, apart from `Connection`, is the given one.
    pub(crate) fn with_header(status: u16, header: &str, body: impl Into<Vec<u8>>) -> Self {
        // The archive repeats the number instead of giving a reason.
        let head = format!("HTTP/1.1 {status} {status}\r\nConnection: close\r\n{header}\r\n\r\n");
        let mut bytes = head.into_bytes();
        bytes.extend(body.into());
        Answer {
            bytes,
            stalls: false,
        }
    }

    /// A successful answer with a single column of type `long`, named `long`.
    pub(crate) fn longs(values: impl IntoIterator<Item = i64>) -> Self {
        let rows: Vec<_> = values
            .into_iter()
            .map(|value| format!("[{value}]"))
            .collect();
        let metadata = r#"{"name": "long", "datatype": "long"}"#;
        let data = rows.join(",");
        Self::new(
            200,
            format!(r#"{{"metadata": [{metadata}], "data": [{data}]}}"#),
        )
    }

    /// A successful answer with the given number of columns. The rows are JSON.
    pub(crate) fn table(columns: usize, rows: &str) -> Self {
        let metadata = vec!["{}"; columns].join(",");
        Self::new(
            200,
            format!(r#"{{"metadata": [{metadata}], "data": [{rows}]}}"#),
        )
    }

    /// Sends no answer at all.
    pub(crate) fn nothing() -> Self {
        Answer {
            bytes: Vec::new(),
            stalls: false,
        }
    }

    /// Keeps the connection open after the answer.
    pub(crate) fn then_stall(self) -> Self {
        Answer {
            stalls: true,
            ..self
        }
    }

    fn send(self, mut stream: TcpStream) -> io::Result<()> {
        stream.write_all(&self.bytes)?;
        if self.stalls {
            stream.set_read_timeout(Some(Duration::from_secs(60)))?;
            stream.read_to_end(&mut Vec::new())?;
        }
        Ok(())
    }
}
