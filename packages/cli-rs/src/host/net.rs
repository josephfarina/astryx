//! One HTTP GET, as the CLI's `fetch` calls make it. The WebAssembly build
//! asks its host to make it (`imports.rs`); a host that offers no network
//! answers as a machine with no connection does.

use std::time::Duration;

/// A GET request.
pub struct Request<'a> {
    pub url: &'a str,
    pub headers: &'a [(&'a str, &'a str)],
    /// The whole request, body included, must end within this.
    pub timeout: Duration,
    /// How many redirects to follow; with 0 a redirect is the response.
    pub redirects: u32,
    /// The most body bytes to read; a longer body is cut at that length.
    pub max_body: u64,
}

/// The answer, whatever its status.
pub struct Response {
    pub status: u16,
    /// Header names in lower case.
    pub headers: Vec<(String, String)>,
    /// The body, at most `max_body` bytes of it.
    pub body: Vec<u8>,
    /// Reading the body failed part way.
    pub body_error: Option<Error>,
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        let name = name.to_ascii_lowercase();
        self.headers.iter().find(|(k, _)| *k == name).map(|(_, v)| v.as_str())
    }
}

/// Why no answer came, as undici tells it apart.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    /// The timeout ran out.
    Timeout,
    /// Anything else on the way: no route, no name, a refused connection,
    /// a broken stream.
    Failed,
}

/// Makes `req`; `on_head` runs once the status and headers have arrived,
/// before the body is read.
pub fn get(req: &Request, on_head: &mut dyn FnMut()) -> Result<Response, Error> {
    #[cfg(not(target_os = "wasi"))]
    {
        native::get(req, on_head)
    }
    #[cfg(target_os = "wasi")]
    {
        super::imports::fetch(req, on_head)
    }
}

#[cfg(not(target_os = "wasi"))]
mod native {
    use super::{Error, Request, Response};
    use std::io::Read;

    pub fn get(req: &Request, on_head: &mut dyn FnMut()) -> Result<Response, Error> {
        let agent = ureq::AgentBuilder::new().timeout(req.timeout).redirects(req.redirects).build();
        let mut call = agent.get(req.url);
        for (k, v) in req.headers {
            call = call.set(k, v);
        }
        let resp = match call.call() {
            Ok(r) => r,
            Err(ureq::Error::Status(_, r)) => r,
            Err(ureq::Error::Transport(t)) => return Err(if transport_timed_out(&t) { Error::Timeout } else { Error::Failed }),
        };
        on_head();
        let status = resp.status();
        let headers = resp
            .headers_names()
            .into_iter()
            .filter_map(|n| resp.header(&n).map(|v| (n.to_ascii_lowercase(), v.to_string())))
            .collect();
        let mut body = Vec::new();
        let body_error = match resp.into_reader().take(req.max_body).read_to_end(&mut body) {
            Ok(_) => None,
            Err(e) if matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock) => Some(Error::Timeout),
            Err(_) => Some(Error::Failed),
        };
        Ok(Response { status, headers, body, body_error })
    }

    /// A transport error from the timeout: an I/O error of kind TimedOut
    /// (or WouldBlock, a socket read deadline) somewhere in its chain.
    fn transport_timed_out(t: &ureq::Transport) -> bool {
        let mut source = std::error::Error::source(t);
        while let Some(e) = source {
            if let Some(io) = e.downcast_ref::<std::io::Error>() {
                if matches!(io.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock) {
                    return true;
                }
            }
            source = e.source();
        }
        t.kind() == ureq::ErrorKind::Io && t.to_string().to_lowercase().contains("timed out")
    }
}
