//! The images a page names by an https address, fetched once while the page
//! renders, so the file carries them (`foundation/render/remote-images.mjs`).
//! A fetch sends no cookies or credentials, takes only an image up to the
//! size a render carries of one file, and stops at a time limit for each
//! image and one for all of them.

use super::assets::Fetched;
use std::collections::HashMap;
use std::io::Read;
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// How long one image may take, from the request to its last byte.
const REMOTE_IMAGE_TIMEOUT_MS: u64 = 5000;

/// How long a request may wait for its first answer.
const REMOTE_IMAGE_ANSWER_MS: u64 = 2000;

/// How long all the images of one render may take together.
const REMOTE_IMAGES_BUDGET_MS: u64 = 15000;

/// How many images are fetched at once.
const AT_ONCE: usize = 6;

/// How many redirects a request follows.
const MOST_REDIRECTS: usize = 5;

/// `imageTypeOf(bytes)`.
pub fn image_type_of(bytes: &[u8]) -> Option<&'static str> {
    let at = |i: usize, text: &[u8]| bytes.len() >= i + text.len() && &bytes[i..i + text.len()] == text;
    if at(0, b"\x89PNG\r\n\x1a\n") {
        return Some("image/png");
    }
    if bytes.len() >= 3 && bytes[0] == 0xff && bytes[1] == 0xd8 && bytes[2] == 0xff {
        return Some("image/jpeg");
    }
    if at(0, b"GIF87a") || at(0, b"GIF89a") {
        return Some("image/gif");
    }
    if at(0, b"RIFF") && at(8, b"WEBP") {
        return Some("image/webp");
    }
    if at(4, b"ftypavif") || at(4, b"ftypavis") {
        return Some("image/avif");
    }
    if at(0, b"BM") {
        return Some("image/bmp");
    }
    if bytes.len() >= 4 && bytes[0] == 0 && bytes[1] == 0 && bytes[2] == 1 && bytes[3] == 0 {
        return Some("image/x-icon");
    }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]);
    let head = head.strip_prefix('\u{FEFF}').unwrap_or(&head);
    let head = head.trim_start_matches(|c: char| crate::commands::gap_report::api::js_trim(&c.to_string()).is_empty());
    if head.starts_with('<') && regress::Regex::with_flags(r"<svg[\s>]", "i").unwrap().find(head).is_some() {
        return Some("image/svg+xml");
    }
    None
}

#[derive(Default)]
struct State {
    answered: usize,
    unanswered: usize,
    in_flight: usize,
}

/// The remote images of one render.
pub struct RemoteImages {
    pub results: HashMap<String, Fetched>,
    asked: Vec<String>,
    started: Option<Instant>,
    state: Arc<(Mutex<State>, Condvar)>,
}

const LATE: &str = "the render ran out of the time it gives remote images";
const NOT_ASKED: &str = "not asked: the network answered none of the first images the render asked for";

fn too_big() -> String {
    format!("larger than {} MB, the most a rendered page carries of one file", super::page::MAX_ASSET_BYTES / 1048576)
}

/// What one request gave: an answer, or how it failed.
enum Outcome {
    Answer(Fetched),
    /// No answer: whether its time ran out.
    NoAnswer { timed_out: bool },
    /// An answer, then a failure while the body came.
    Cut { timed_out: bool },
}

/// One GET, following same-scheme redirects with no credentials, read to its
/// end or to the size limit. Sends on `answered` when headers arrive.
fn request(href: &str, deadline: Instant, answered: &mpsc::Sender<()>) -> Outcome {
    let agent = ureq::AgentBuilder::new().redirects(0).timeout(deadline.saturating_duration_since(Instant::now())).build();
    let mut url = href.to_string();
    let mut redirects = 0;
    loop {
        let result = agent.get(&url).set("accept", "image/*").call();
        let response = match result {
            Ok(r) => r,
            Err(ureq::Error::Status(_, r)) => r,
            Err(ureq::Error::Transport(t)) => {
                let timed_out = Instant::now() >= deadline || matches!(t.kind(), ureq::ErrorKind::Io) && t.to_string().contains("timed out");
                return Outcome::NoAnswer { timed_out };
            }
        };
        let status = response.status();
        if (300..400).contains(&status) && redirects < MOST_REDIRECTS {
            if let Some(location) = response.header("location") {
                let base = url::Url::parse(&url).ok();
                let next = base.as_ref().and_then(|b| b.join(location).ok());
                let _ = answered.send(());
                let Some(next) = next else { return Outcome::Answer(Fetched::Failed { reason: "it moved to an address that is not valid".into(), answered: false }) };
                if !next.username().is_empty() || next.password().is_some() {
                    return Outcome::Answer(Fetched::Failed { reason: "it moved to an address that holds a user name or password, which a render never sends".into(), answered: false });
                }
                if next.scheme() != "https" {
                    return Outcome::Answer(Fetched::Failed { reason: "it moved to an address that is not https".into(), answered: false });
                }
                url = next.to_string();
                redirects += 1;
                continue;
            }
        }
        let _ = answered.send(());
        if !(200..300).contains(&status) {
            return Outcome::Answer(Fetched::Failed { reason: format!("the server answered {status}"), answered: false });
        }
        let kind = response.header("content-type").unwrap_or("").split(';').next().unwrap_or("").trim().to_lowercase();
        if !kind.starts_with("image/") {
            return Outcome::Answer(Fetched::Failed { reason: "not an image".into(), answered: true });
        }
        let max = super::page::MAX_ASSET_BYTES;
        if response.header("content-length").and_then(|l| l.trim().parse::<f64>().ok()).map_or(false, |l| l > max as f64) {
            return Outcome::Answer(Fetched::Failed { reason: too_big(), answered: false });
        }
        let mut bytes = vec![];
        let mut reader = response.into_reader().take(max + 1);
        if reader.read_to_end(&mut bytes).is_err() {
            return Outcome::Cut { timed_out: Instant::now() >= deadline };
        }
        if bytes.len() as u64 > max {
            return Outcome::Answer(Fetched::Failed { reason: too_big(), answered: false });
        }
        return Outcome::Answer(match image_type_of(&bytes) {
            Some(image) => Fetched::Uri(format!("data:{image};base64,{}", super::page::base64(&bytes))),
            None => Fetched::Failed { reason: "not an image".into(), answered: true },
        });
    }
}

impl RemoteImages {
    pub fn new() -> Self {
        RemoteImages { results: HashMap::new(), asked: vec![], started: None, state: Arc::new((Mutex::new(State::default()), Condvar::new())) }
    }

    /// Fetch each address no earlier call fetched, a few at a time.
    pub fn get(&mut self, urls: &[String]) {
        let mut wanted: Vec<String> = vec![];
        for u in urls {
            if !self.asked.contains(u) && !wanted.contains(u) {
                wanted.push(u.clone());
            }
        }
        if wanted.is_empty() {
            return;
        }
        self.asked.extend(wanted.iter().cloned());
        let started = *self.started.get_or_insert_with(Instant::now);
        let budget_end = started + Duration::from_millis(REMOTE_IMAGES_BUDGET_MS);
        let queue = Arc::new(Mutex::new((0usize, wanted.clone())));
        let (tx, rx) = mpsc::channel::<(String, Fetched)>();
        let workers = AT_ONCE.min(wanted.len());
        let mut handles = vec![];
        for _ in 0..workers {
            let queue = Arc::clone(&queue);
            let tx = tx.clone();
            let state = Arc::clone(&self.state);
            handles.push(std::thread::spawn(move || loop {
                {
                    // With no answer yet and one gone unanswered, wait for
                    // every request in flight before asking for more.
                    let (lock, cv) = &*state;
                    let mut s = lock.lock().unwrap();
                    while s.answered == 0 && s.unanswered > 0 && s.in_flight > 0 {
                        s = cv.wait(s).unwrap();
                    }
                }
                let url = {
                    let mut q = queue.lock().unwrap();
                    if q.0 >= q.1.len() {
                        return;
                    }
                    let u = q.1[q.0].clone();
                    q.0 += 1;
                    u
                };
                let answer = one(&url, budget_end, &state);
                let _ = tx.send((url, answer));
            }));
        }
        drop(tx);
        for (url, answer) in rx {
            self.results.insert(url, answer);
        }
        for h in handles {
            let _ = h.join();
        }
    }

    /// Every address fetched, and every one that was not, with why, in the
    /// order the page names them.
    pub fn summary(&self) -> (Vec<String>, Vec<(String, String)>) {
        let mut fetched = vec![];
        let mut failed = vec![];
        for url in &self.asked {
            match self.results.get(url) {
                Some(Fetched::Uri(_)) => fetched.push(url.clone()),
                Some(Fetched::Failed { reason, .. }) => failed.push((url.clone(), reason.clone())),
                None => {}
            }
        }
        (fetched, failed)
    }
}

/// `one(url)`.
fn one(url: &str, budget_end: Instant, state: &Arc<(Mutex<State>, Condvar)>) -> Fetched {
    let address = if url.starts_with("//") { format!("https:{url}") } else { url.to_string() };
    let Ok(parsed) = url::Url::parse(&address) else { return Fetched::Failed { reason: "not a valid address".into(), answered: false } };
    if parsed.scheme() != "https" {
        return Fetched::Failed { reason: "not an https address".into(), answered: false };
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Fetched::Failed { reason: "the address holds a user name or password, which a render never sends".into(), answered: false };
    }
    if Instant::now() >= budget_end {
        return Fetched::Failed { reason: LATE.into(), answered: false };
    }
    let (lock, cv) = &**state;
    {
        let mut s = lock.lock().unwrap();
        if s.answered == 0 && s.unanswered > 0 {
            return Fetched::Failed { reason: NOT_ASKED.into(), answered: false };
        }
        s.in_flight += 1;
    }
    let now = Instant::now();
    let deadline = (now + Duration::from_millis(REMOTE_IMAGE_TIMEOUT_MS)).min(budget_end);
    let answer_by = (now + Duration::from_millis(REMOTE_IMAGE_ANSWER_MS)).min(deadline);
    let href = parsed.to_string();
    let (answered_tx, answered_rx) = mpsc::channel::<()>();
    let (done_tx, done_rx) = mpsc::channel::<Outcome>();
    std::thread::spawn(move || {
        let _ = done_tx.send(request(&href, deadline, &answered_tx));
    });
    // The first answer must come in time; then the whole image.
    let got_answer = match answered_rx.recv_timeout(answer_by.saturating_duration_since(Instant::now())) {
        Ok(()) => true,
        Err(mpsc::RecvTimeoutError::Disconnected) => false,
        Err(mpsc::RecvTimeoutError::Timeout) => false,
    };
    let outcome = if got_answer || Instant::now() < answer_by {
        done_rx.recv_timeout(deadline.saturating_duration_since(Instant::now())).unwrap_or(if got_answer { Outcome::Cut { timed_out: true } } else { Outcome::NoAnswer { timed_out: true } })
    } else {
        // The request may still have failed by itself just now.
        done_rx.try_recv().unwrap_or(Outcome::NoAnswer { timed_out: true })
    };
    let late = Instant::now() >= budget_end;
    let answer_secs = REMOTE_IMAGE_ANSWER_MS.min(REMOTE_IMAGE_TIMEOUT_MS) as f64 / 1000.0;
    let result = {
        let mut s = lock.lock().unwrap();
        let r = match outcome {
            Outcome::Answer(f) => {
                if !matches!(&f, Fetched::Failed { reason, .. } if reason.starts_with("the server answered") || reason.starts_with("it moved")) {
                    s.answered += 1;
                }
                f
            }
            Outcome::NoAnswer { timed_out } => {
                if late {
                    Fetched::Failed { reason: LATE.into(), answered: false }
                } else {
                    s.unanswered += 1;
                    let reason = if timed_out { format!("no answer within {} s", crate::json::js_number_to_string(answer_secs)) } else { "the network could not reach it".into() };
                    Fetched::Failed { reason, answered: false }
                }
            }
            Outcome::Cut { timed_out } => {
                if late {
                    Fetched::Failed { reason: LATE.into(), answered: false }
                } else if timed_out {
                    Fetched::Failed { reason: format!("the image did not arrive within {} s", crate::json::js_number_to_string(REMOTE_IMAGE_TIMEOUT_MS as f64 / 1000.0)), answered: false }
                } else {
                    Fetched::Failed { reason: "the connection closed before the image arrived".into(), answered: false }
                }
            }
        };
        s.in_flight -= 1;
        r
    };
    cv.notify_all();
    result
}
