//! The `astryx_host` imports: what the WebAssembly build asks of the program
//! that hosts it, beyond WASI. A request is a kind ("fetch" or "run") and a
//! JSON body; the host keeps its JSON answer until `take` copies it into the
//! module's memory. A host answers -1 for a kind of request it does not
//! offer, as the offer-nothing host module does for every request
//! (`wasm/host-none.wat`, for runtimes such as wasmtime).

use super::{net, process};
use base64::Engine;
use serde_json::{json, Map, Value};

#[link(wasm_import_module = "astryx_host")]
extern "C" {
    /// Runs one request; returns the length of its answer in bytes, or -1
    /// when the host does not offer this kind of request.
    #[link_name = "request"]
    fn host_request(kind: *const u8, kind_len: usize, body: *const u8, body_len: usize) -> i32;
    /// Copies the answer of the last request into `buf`, which holds as many
    /// bytes as `request` returned.
    #[link_name = "take"]
    fn host_take(buf: *mut u8, buf_len: usize);
}

fn call(kind: &str, body: &Value) -> Option<Value> {
    let body = body.to_string();
    // SAFETY: both buffers stay valid for their lengths during the call.
    let n = unsafe { host_request(kind.as_ptr(), kind.len(), body.as_ptr(), body.len()) };
    if n < 0 {
        return None;
    }
    let mut buf = vec![0u8; n as usize];
    // SAFETY: `buf` holds the `n` bytes the host copies.
    unsafe { host_take(buf.as_mut_ptr(), buf.len()) };
    serde_json::from_slice(&buf).ok()
}

fn bytes(v: &Value) -> Vec<u8> {
    v.as_str().and_then(|b| base64::engine::general_purpose::STANDARD.decode(b).ok()).unwrap_or_default()
}

fn net_error(v: &Value) -> Option<net::Error> {
    match v.as_str()? {
        "timeout" => Some(net::Error::Timeout),
        _ => Some(net::Error::Failed),
    }
}

/// `net::get` through the host. A host without a network answers as a
/// machine with no connection does.
pub fn fetch(req: &net::Request, on_head: &mut dyn FnMut()) -> Result<net::Response, net::Error> {
    let headers: Map<String, Value> = req.headers.iter().map(|(k, v)| (k.to_string(), json!(v))).collect();
    let body = json!({
        "url": req.url,
        "headers": headers,
        "timeoutMs": req.timeout.as_millis() as u64,
        "redirects": req.redirects,
        "maxBody": req.max_body,
    });
    let Some(answer) = call("fetch", &body) else { return Err(net::Error::Failed) };
    if let Some(e) = net_error(&answer["error"]) {
        return Err(e);
    }
    on_head();
    let headers = answer["headers"]
        .as_object()
        .map(|h| h.iter().map(|(k, v)| (k.to_ascii_lowercase(), v.as_str().unwrap_or_default().to_string())).collect())
        .unwrap_or_default();
    Ok(net::Response {
        status: answer["status"].as_u64().unwrap_or(0) as u16,
        headers,
        body: bytes(&answer["body"]),
        body_error: net_error(&answer["bodyError"]),
    })
}

/// `process::run` (or `run_self` when `this_cli`) through the host.
pub fn run(cmd: &process::Command, this_cli: bool) -> Result<process::Output, process::StartError> {
    use std::io::Write;
    let env: Map<String, Value> = cmd.env.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
    let body = json!({
        "program": if this_cli { Value::Null } else { json!(cmd.program) },
        "self": this_cli,
        "args": cmd.args,
        "cwd": cmd.cwd,
        "env": env,
        "timeoutMs": cmd.timeout.map(|t| t.as_millis() as u64),
        "inheritOutput": cmd.inherit_output,
    });
    if cmd.inherit_output {
        // The program writes to the same streams: this process's output
        // goes first.
        let _ = std::io::stdout().flush();
        let _ = std::io::stderr().flush();
    }
    let Some(answer) = call("run", &body) else { return Err(process::StartError::Unsupported) };
    match answer["error"].as_str() {
        Some("ENOENT") => return Err(process::StartError::NotFound),
        Some(_) => return Err(process::StartError::Denied),
        None => {}
    }
    Ok(process::Output {
        code: answer["code"].as_i64().map(|c| c as i32),
        timed_out: answer["timedOut"].as_bool().unwrap_or(false),
        stdout: bytes(&answer["stdout"]),
        stderr: bytes(&answer["stderr"]),
    })
}
