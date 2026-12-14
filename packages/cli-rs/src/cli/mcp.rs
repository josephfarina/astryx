//! `astryx mcp`: the CLI's commands as MCP tools over stdio
//! (clients/cli/commands/mcp.mjs, lib/mcp-tools.mjs and lib/mcp-server.mjs).
//!
//! Each tool call runs this binary once with the command's words and
//! `--json`, and answers with what that run printed.

use crate::cli::command::{CmdResult, Invocation, Out};
use crate::json::{Map, Value};
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Options every run gives itself, never a tool input.
const RUN_OPTIONS: [&str; 2] = ["--json", "--version"];

/// The tool input that names the folder a command runs in.
const CWD_INPUT: &str = "cwd";

/// The commands a docs-only server offers.
const DOCS_ONLY_COMMANDS: [&str; 9] = ["search", "build", "component", "hook", "docs", "template", "discover", "theme list", "theme targets"];

/// Inputs a docs-only server leaves out: they write files or reach outside
/// the CLI's own release.
const DOCS_ONLY_OMITTED_INPUTS: [&str; 5] = ["package", "base", "path", "cdn", "overwrite"];

/// The protocol versions this server speaks, newest first.
const PROTOCOL_VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const INTERNAL_ERROR: i64 = -32603;

/// How an option takes its value.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Takes {
    Flag,
    Value,
    OptionalValue,
}

#[derive(Debug, Clone)]
struct OptionEntry {
    key: String,
    long: String,
    takes: Takes,
    variadic: bool,
}

#[derive(Debug, Clone)]
struct ArgEntry {
    key: String,
    variadic: bool,
}

/// One tool: a command that answers with --json.
#[derive(Debug, Clone)]
pub struct Tool {
    name: String,
    words: Vec<String>,
    title: String,
    description: Value,
    input_schema: Value,
    args: Vec<ArgEntry>,
    options: Vec<OptionEntry>,
    docs_only: bool,
}

/// What Commander's `new Option(flags)` reads from the flags.
struct ParsedFlags {
    long: Option<String>,
    required: bool,
    optional: bool,
    variadic: bool,
}

/// Commander's flag parsing: the long flag, and whether the value is
/// required (`<x>`), optional (`[x]`) and variadic (`x...`).
fn parse_flags(flags: &str) -> ParsedFlags {
    let parts: Vec<&str> = flags.split(|c| c == ' ' || c == '|' || c == ',').filter(|p| !p.is_empty()).collect();
    let mut long = None;
    let mut i = 0;
    if parts.len() > 1 && parts[0].len() == 2 && parts[0].starts_with('-') && !parts[0].starts_with("--") {
        i = 1;
    }
    if let Some(p) = parts.get(i) {
        if p.starts_with("--") {
            long = Some(p.to_string());
        }
    }
    let required = flags.contains('<');
    let optional = flags.contains('[');
    let variadic = flags.contains("...>") || flags.contains("...]");
    ParsedFlags { long, required, optional, variadic }
}

fn flatten(commands: &[Value], out: &mut Vec<Value>) {
    for c in commands {
        out.push(c.clone());
        if let Some(subs) = c.get("subcommands").and_then(|s| s.as_array()) {
            flatten(subs, out);
        }
    }
}

fn option_entry(manifest_option: &Value) -> Result<OptionEntry, String> {
    let flag = manifest_option.get("flag").and_then(|f| f.as_str()).unwrap_or("");
    let parsed = parse_flags(flag);
    let long = parsed.long.ok_or_else(|| format!("{flag} has no long flag, so it has no tool input name"))?;
    let takes = if parsed.required {
        Takes::Value
    } else if parsed.optional {
        Takes::OptionalValue
    } else {
        Takes::Flag
    };
    let default_is_list = manifest_option.get("default").map(|d| d.is_array()).unwrap_or(false);
    Ok(OptionEntry { key: long[2..].to_string(), long, takes, variadic: takes != Takes::Flag && (parsed.variadic || default_is_list) })
}

fn option_schema(manifest_option: &Value, entry: &OptionEntry, describe: bool) -> Value {
    let mut value = Map::new();
    if entry.takes == Takes::Flag {
        value.insert("type".into(), Value::String("boolean".into()));
    } else {
        let mut string = Map::new();
        string.insert("type".into(), Value::String("string".into()));
        if let Some(choices) = manifest_option.get("choices").and_then(|c| c.as_array()).filter(|c| !c.is_empty()) {
            string.insert("enum".into(), Value::Array(choices.clone()));
        }
        value = string;
        if entry.variadic {
            let mut list = Map::new();
            list.insert("type".into(), Value::String("array".into()));
            list.insert("items".into(), Value::Object(value));
            value = list;
        } else if entry.takes == Takes::OptionalValue {
            let mut any = Map::new();
            let mut boolean = Map::new();
            boolean.insert("type".into(), Value::String("boolean".into()));
            any.insert("anyOf".into(), Value::Array(vec![Value::Object(boolean), Value::Object(value)]));
            value = any;
        }
    }
    if describe {
        if let Some(d) = manifest_option.get("description").filter(|d| d.as_str().map(|s| !s.is_empty()).unwrap_or(false)) {
            value.insert("description".into(), d.clone());
        }
    }
    if let Some(d) = manifest_option.get("default") {
        value.insert("default".into(), d.clone());
    }
    Value::Object(value)
}

/// `toolRootOptions(manifest, docsOnly)`: the program options a tool takes.
fn tool_root_options(manifest: &Value, docs_only: bool) -> Vec<Value> {
    manifest
        .get("globalOptions")
        .and_then(|g| g.as_array())
        .map(|opts| {
            opts.iter()
                .filter(|o| {
                    let long = parse_flags(o.get("flag").and_then(|f| f.as_str()).unwrap_or("")).long.unwrap_or_default();
                    !RUN_OPTIONS.contains(&long.as_str()) && !(docs_only && long.len() >= 2 && DOCS_ONLY_OMITTED_INPUTS.contains(&&long[2..]))
                })
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

fn tool_of(command: &Value, root_options: &[Value], docs_only: bool) -> Result<Tool, String> {
    let name = command.get("name").and_then(|n| n.as_str()).unwrap_or("").to_string();
    let words: Vec<String> = name.split(' ').map(String::from).collect();
    let offered = |key: &str| !docs_only || !DOCS_ONLY_OMITTED_INPUTS.contains(&key);
    let mut properties = Map::new();
    let mut required: Vec<Value> = Vec::new();
    let mut args = Vec::new();
    for arg in command.get("arguments").and_then(|a| a.as_array()).cloned().unwrap_or_default() {
        let key = arg.get("name").and_then(|n| n.as_str()).unwrap_or("").to_string();
        if !offered(&key) {
            continue;
        }
        let variadic = arg.get("variadic").and_then(|v| v.as_bool()).unwrap_or(false);
        let mut item = Map::new();
        item.insert("type".into(), Value::String("string".into()));
        let mut prop = if variadic {
            let mut list = Map::new();
            list.insert("type".into(), Value::String("array".into()));
            list.insert("items".into(), Value::Object(item));
            list
        } else {
            item
        };
        if let Some(d) = arg.get("description").filter(|d| d.as_str().map(|s| !s.is_empty()).unwrap_or(false)) {
            prop.insert("description".into(), d.clone());
        }
        properties.insert(key.clone(), Value::Object(prop));
        if arg.get("required").and_then(|r| r.as_bool()).unwrap_or(false) {
            required.push(Value::String(key.clone()));
        }
        args.push(ArgEntry { key, variadic });
    }
    let mut options = Vec::new();
    let own: Vec<(Value, bool)> = command
        .get("options")
        .and_then(|o| o.as_array())
        .map(|o| o.iter().filter(|x| x.get("available") != Some(&Value::Bool(false))).map(|x| (x.clone(), true)).collect())
        .unwrap_or_default();
    for (manifest_option, describe) in own.into_iter().chain(root_options.iter().map(|o| (o.clone(), false))) {
        let entry = option_entry(&manifest_option)?;
        if !offered(&entry.key) {
            continue;
        }
        properties.insert(entry.key.clone(), option_schema(&manifest_option, &entry, describe));
        options.push(entry);
    }
    if !docs_only {
        let mut cwd = Map::new();
        cwd.insert("type".into(), Value::String("string".into()));
        properties.insert(CWD_INPUT.into(), Value::Object(cwd));
    }
    let mut schema = Map::new();
    schema.insert("type".into(), Value::String("object".into()));
    schema.insert("properties".into(), Value::Object(properties));
    if !required.is_empty() {
        schema.insert("required".into(), Value::Array(required));
    }
    schema.insert("additionalProperties".into(), Value::Bool(false));
    Ok(Tool {
        name: words.join("_"),
        title: format!("astryx {name}"),
        description: command.get("description").cloned().unwrap_or(Value::Null),
        words,
        input_schema: Value::Object(schema),
        args,
        options,
        docs_only,
    })
}

/// `mcpTools(manifest, {docsOnly})`: one tool per command that answers with
/// --json, says how it runs outside a project, and is available.
pub fn mcp_tools(manifest: &Value, docs_only: bool) -> Result<Vec<Tool>, String> {
    let root_options = tool_root_options(manifest, docs_only);
    let mut all = Vec::new();
    flatten(manifest.get("commands").and_then(|c| c.as_array()).map(|c| c.as_slice()).unwrap_or(&[]), &mut all);
    let truthy = |v: Option<&Value>| match v {
        None | Some(Value::Null) | Some(Value::Bool(false)) => false,
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Number(n)) => n.as_f64().map(|f| f != 0.0 && !f.is_nan()).unwrap_or(false),
        Some(_) => true,
    };
    all.iter()
        .filter(|c| truthy(c.get("json")) && truthy(c.get("outsideProject")) && c.get("available") != Some(&Value::Bool(false)))
        .filter(|c| !docs_only || DOCS_ONLY_COMMANDS.contains(&c.get("name").and_then(|n| n.as_str()).unwrap_or("")))
        .map(|c| tool_of(c, &root_options, docs_only))
        .collect()
}

/// The text after the Astryx markers' start, without the markers and the
/// remove line (`projectAgentText(root)`); None where an agent file in
/// reach already holds the Astryx prompt, or when it cannot be rendered.
pub fn project_agent_text(root: &Path) -> Option<String> {
    if crate::cli::nudge::is_astryx_prompt_in_reach(root) {
        return None;
    }
    let cli_root = crate::cli::env::cli_root();
    let block = crate::commands::init::agent_docs::render_agent_docs_block(&root.to_string_lossy(), &cli_root.to_string_lossy()).ok()?;
    const REMOVE_LINE: &str = "To remove this block, run `astryx init --remove-agents`, which removes it from the agent files at the project root and in the folder you run it in; from any other file it leaves, delete everything from ASTRYX:START to ASTRYX:END.";
    let kept: Vec<&str> = block
        .split('\n')
        .filter(|line| {
            let t = line.trim_matches(crate::cli::format::js_ws);
            t != "<!-- ASTRYX:START -->" && t != "<!-- ASTRYX:END -->"
        })
        .filter(|line| *line != REMOVE_LINE)
        .collect();
    Some(kept.join("\n").trim_matches(crate::cli::format::js_ws).to_string())
}

/// `mcpInstructions(manifest, {agentText, docsOnly})`.
pub fn mcp_instructions(manifest: &Value, agent_text: Option<&str>, docs_only: bool) -> String {
    let root_lines: Vec<String> = tool_root_options(manifest, docs_only)
        .iter()
        .map(|o| format!("  {}  {}", o.get("flag").and_then(|f| f.as_str()).unwrap_or(""), crate::cli::format::js_string(o.get("description").unwrap_or(&Value::Null))))
        .collect();
    let tool_rule = "A tool name is the command's words joined by _ (theme build is theme_build), and its inputs are the command's arguments and options under their CLI names: a value option takes a string, and a list takes an array of strings.";
    let mut parts: Vec<String> = Vec::new();
    if let Some(t) = agent_text.filter(|t| !t.is_empty()) {
        parts.push(t.to_string());
    }
    parts.push(crate::cli::format::js_string(manifest.get("description").unwrap_or(&Value::Null)));
    parts.push(if docs_only {
        format!(
            "This server offers only the astryx commands that read the docs, and it answers for the Astryx release it has, which can differ from the one your project uses. Each tool runs one of those commands with --json and answers with its JSON output unchanged. {tool_rule}"
        )
    } else {
        format!("Each tool runs one astryx command in this folder with --json and answers with its JSON output unchanged. {tool_rule}")
    });
    let mut root = vec!["Every tool also takes the root options, which change only the reads their text names:".to_string()];
    root.extend(root_lines);
    parts.push(root.join("\n"));
    if !docs_only {
        parts.push(format!("and {CWD_INPUT}, the folder to run the command in, inside this one (default: this one)."));
    }
    parts.push("A command's full docs are the docs tool with topic cli/commands/<the command's words joined by ->.".to_string());
    parts.join("\n\n")
}

/// `argText(value)`: a string as given, anything else as JSON.
fn arg_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        other => crate::json::stringify(other, 0),
    }
}

fn list_of(value: &Value) -> Vec<String> {
    match value {
        Value::Array(a) => a.iter().map(arg_text).collect(),
        other => vec![arg_text(other)],
    }
}

/// `Object.keys(value)` of a tool's input.
fn keys_of(value: &Value) -> Vec<String> {
    match value {
        Value::Object(m) => crate::json::js_key_order(m.clone()).keys().cloned().collect(),
        Value::Array(a) => (0..a.len()).map(|i| i.to_string()).collect(),
        Value::String(s) => (0..s.encode_utf16().count()).map(|i| i.to_string()).collect(),
        _ => Vec::new(),
    }
}

/// `given[key]` of a tool's input.
fn input_get<'a>(given: &'a Value, key: &str) -> Option<&'a Value> {
    match given {
        Value::Object(m) => m.get(key),
        _ => None,
    }
}

/// A run of one tool: its words and the folder.
#[derive(Debug)]
struct CommandLine {
    argv: Vec<String>,
    cwd: PathBuf,
}

/// `commandLine(tool, input, {root})`: Err is the McpInputError message.
fn command_line(tool: &Tool, input: Option<&Value>, root: &Path) -> Result<CommandLine, String> {
    let empty = Value::Object(Map::new());
    let given = match input {
        None | Some(Value::Null) => &empty,
        Some(v) => v,
    };
    let mut flags: Vec<String> = Vec::new();
    let mut used: Vec<String> = if tool.docs_only { Vec::new() } else { vec![CWD_INPUT.to_string()] };
    for option in &tool.options {
        used.push(option.key.clone());
        let Some(value) = input_get(given, &option.key) else { continue };
        if value.is_null() || value == &Value::Bool(false) {
            continue;
        }
        if option.takes == Takes::Flag {
            if value == &Value::String("false".into()) {
                continue;
            }
            if value == &Value::Bool(true) || value == &Value::String("true".into()) {
                flags.push(option.long.clone());
            } else {
                flags.push(format!("{}={}", option.long, arg_text(value)));
            }
            continue;
        }
        if option.takes == Takes::OptionalValue && value == &Value::Bool(true) {
            flags.push(option.long.clone());
            continue;
        }
        let items = if option.variadic { list_of(value) } else { vec![arg_text(value)] };
        for item in items {
            flags.push(format!("{}={item}", option.long));
        }
    }
    let mut positionals: Vec<String> = Vec::new();
    let mut missing: Option<String> = None;
    for arg in &tool.args {
        used.push(arg.key.clone());
        let value = input_get(given, &arg.key).filter(|v| !v.is_null());
        let Some(value) = value else {
            missing.get_or_insert_with(|| arg.key.clone());
            continue;
        };
        if let Some(m) = &missing {
            return Err(format!("{}: give {m} before {}; the command reads its arguments in order", tool.name, arg.key));
        }
        positionals.extend(if arg.variadic { list_of(value) } else { vec![arg_text(value)] });
    }
    for key in keys_of(given) {
        if used.contains(&key) {
            continue;
        }
        let quoted = crate::json::stringify(&Value::String(key), 0);
        return Err(format!("{} takes no {quoted}{}", tool.name, if tool.docs_only { " on this server" } else { "" }));
    }
    let mut argv = tool.words.clone();
    argv.extend(flags);
    argv.push("--json".into());
    if !positionals.is_empty() {
        argv.push("--".into());
        argv.extend(positionals);
    }
    let cwd = if tool.docs_only { root.to_path_buf() } else { command_folder(input_get(given, CWD_INPUT), root)? };
    Ok(CommandLine { argv, cwd })
}

/// `commandFolder(value, root)`: the folder a tool runs in, inside `root`.
fn command_folder(value: Option<&Value>, root: &Path) -> Result<PathBuf, String> {
    match value {
        None | Some(Value::Null) => Ok(root.to_path_buf()),
        Some(Value::String(s)) if s.is_empty() => Ok(root.to_path_buf()),
        Some(Value::String(s)) => crate::discovery::path_safety::assert_within(s, &root.to_string_lossy(), true, CWD_INPUT).map(PathBuf::from).map_err(|e| e.message),
        Some(_) => Err(format!("{CWD_INPUT} must be a string")),
    }
}

/// What one run printed.
struct RunOutput {
    stdout: String,
    stderr: String,
    exit_code: Option<i32>,
}

/// A running tool call, which a cancel notification stops.
#[derive(Default)]
struct Running {
    child: Option<std::process::Child>,
    aborted: bool,
}

/// The id of a request as a `Map` key (SameValueZero over JSON values).
fn id_key(id: &Value) -> String {
    crate::json::stringify(id, 0)
}

/// The shared state of one server.
struct Server {
    tools: Vec<Tool>,
    version: String,
    instructions: String,
    root: PathBuf,
    batches: bool,
    running: Mutex<HashMap<String, Arc<Mutex<Running>>>>,
    output: Mutex<std::io::Stdout>,
    input: Mutex<InputState>,
    input_changed: std::sync::Condvar,
}

/// Where reading the input stands, for the replies that come later.
///
/// The JS server reads, in one turn of Node's event loop, everything its
/// input already holds, its end included, before it learns that a command
/// it started has finished; when the input ends, it stops every call still
/// running and sends no reply for it. So here a call's reply waits until
/// the reader has drained the input after the call came in and found it
/// still open, as Node does before it turns to a finished command; a call
/// that the end of input reaches first is stopped, whenever its command
/// finished.
#[derive(Default)]
struct InputState {
    /// How many reads have returned input.
    reads: u64,
    /// The read count when the reader last found no input waiting.
    idle_after: Option<u64>,
    closed: bool,
}

fn error_reply(id: Value, code: i64, message: &str) -> Value {
    let mut err = Map::new();
    err.insert("code".into(), Value::from(code));
    err.insert("message".into(), Value::String(message.into()));
    let mut m = Map::new();
    m.insert("jsonrpc".into(), Value::String("2.0".into()));
    m.insert("id".into(), id);
    m.insert("error".into(), Value::Object(err));
    Value::Object(m)
}

fn result_reply(id: Value, result: Value) -> Value {
    let mut m = Map::new();
    m.insert("jsonrpc".into(), Value::String("2.0".into()));
    m.insert("id".into(), id);
    m.insert("result".into(), result);
    Value::Object(m)
}

fn tool_result(run: &RunOutput) -> Value {
    let mut texts: Vec<&String> = [&run.stdout, &run.stderr].into_iter().filter(|t| !t.is_empty()).collect();
    let blank = String::new();
    if texts.is_empty() {
        texts.push(&blank);
    }
    let content: Vec<Value> = texts
        .into_iter()
        .map(|t| {
            let mut m = Map::new();
            m.insert("type".into(), Value::String("text".into()));
            m.insert("text".into(), Value::String(t.clone()));
            Value::Object(m)
        })
        .collect();
    let mut m = Map::new();
    m.insert("content".into(), Value::Array(content));
    m.insert("isError".into(), Value::Bool(run.exit_code != Some(0)));
    Value::Object(m)
}

/// A reply, or the work that makes one (a tool call that runs a command).
enum Reply {
    None,
    Now(Value),
    Later(Pending),
}

/// A tool call's reply, worked out on a thread of its own.
#[cfg(not(target_os = "wasi"))]
type Pending = std::thread::JoinHandle<Option<Value>>;

/// A tool call's reply. WASI has no threads: the server works it out before
/// it reads on, so it is ready.
#[cfg(target_os = "wasi")]
struct Pending(Option<Value>);

#[cfg(target_os = "wasi")]
impl Pending {
    fn join(self) -> std::thread::Result<Option<Value>> {
        Ok(self.0)
    }
}

fn later(work: impl FnOnce() -> Option<Value> + Send + 'static) -> Pending {
    #[cfg(not(target_os = "wasi"))]
    return std::thread::spawn(work);
    #[cfg(target_os = "wasi")]
    Pending(work())
}

/// Runs `f` on a thread the server waits for at the end, or right away
/// where there are no threads.
fn in_background(pending: &mut Vec<std::thread::JoinHandle<()>>, f: impl FnOnce() + Send + 'static) {
    match crate::host::threads::SUPPORTED {
        true => pending.push(std::thread::spawn(f)),
        false => f(),
    }
}

impl Reply {
    fn wait(self) -> Option<Value> {
        match self {
            Reply::None => None,
            Reply::Now(v) => Some(v),
            Reply::Later(h) => h.join().unwrap_or(None),
        }
    }
}

impl Server {
    /// Wait until the reader has drained the input after read `came_in` and
    /// found it still open (true), or the input has ended (false).
    fn open_after(&self, came_in: u64) -> bool {
        // WASI reads no input while a command runs: the input is open.
        if !crate::host::threads::SUPPORTED {
            return true;
        }
        let mut state = self.input.lock().unwrap();
        loop {
            if state.idle_after.map(|r| r >= came_in).unwrap_or(false) {
                return true;
            }
            if state.closed {
                return false;
            }
            state = self.input_changed.wait(state).unwrap();
        }
    }

    fn send(&self, message: &Value) {
        let mut out = self.output.lock().unwrap();
        let _ = writeln!(out, "{}", crate::json::stringify(message, 0));
        let _ = out.flush();
    }

    fn call_tool(self: &Arc<Self>, id: Value, params: Option<&Value>) -> Reply {
        let name = params.and_then(|p| p.get("name"));
        let Some(tool) = name.and_then(|n| n.as_str()).and_then(|n| self.tools.iter().find(|t| t.name == n)) else {
            let shown = match name {
                None => "undefined".to_string(),
                Some(v) => crate::cli::format::js_string(v),
            };
            return Reply::Now(error_reply(id, INVALID_PARAMS, &format!("Unknown tool: {shown}")));
        };
        let line = match command_line(tool, params.and_then(|p| p.get("arguments")), &self.root) {
            Ok(l) => l,
            Err(message) => {
                let mut text = Map::new();
                text.insert("type".into(), Value::String("text".into()));
                text.insert("text".into(), Value::String(message));
                let mut result = Map::new();
                result.insert("content".into(), Value::Array(vec![Value::Object(text)]));
                result.insert("isError".into(), Value::Bool(true));
                return Reply::Now(result_reply(id, Value::Object(result)));
            }
        };
        let running = Arc::new(Mutex::new(Running::default()));
        let came_in = self.input.lock().unwrap().reads;
        let key = id_key(&id);
        self.running.lock().unwrap().insert(key.clone(), running.clone());
        let server = self.clone();
        Reply::Later(later(move || {
            let outcome = run_command(&line, &running);
            let open = server.open_after(came_in);
            server.running.lock().unwrap().remove(&key);
            if !open || running.lock().unwrap().aborted {
                return None;
            }
            Some(match outcome {
                Ok(run) => result_reply(id, tool_result(&run)),
                Err(e) => error_reply(id, INTERNAL_ERROR, &format!("Internal error: {e}")),
            })
        }))
    }

    fn handle(self: &Arc<Self>, message: &Value) -> Reply {
        let Value::Object(m) = message else {
            return Reply::Now(error_reply(Value::Null, INVALID_REQUEST, "Invalid request"));
        };
        let id = m.get("id").cloned();
        let is_request = id.as_ref().map(|i| !i.is_null()).unwrap_or(false);
        let params = m.get("params");
        let Some(method) = m.get("method").and_then(|v| v.as_str()) else {
            if m.contains_key("result") || m.contains_key("error") {
                return Reply::None;
            }
            return Reply::Now(error_reply(if is_request { id.unwrap() } else { Value::Null }, INVALID_REQUEST, "Invalid request"));
        };
        if !is_request {
            if method == "notifications/cancelled" {
                if let Some(request) = params.and_then(|p| p.get("requestId")) {
                    let found = self.running.lock().unwrap().get(&id_key(request)).cloned();
                    if let Some(running) = found {
                        let mut r = running.lock().unwrap();
                        r.aborted = true;
                        if let Some(child) = r.child.as_mut() {
                            let _ = child.kill();
                        }
                    }
                }
            }
            return Reply::None;
        }
        let id = id.unwrap();
        match method {
            "initialize" => {
                let asked = params.and_then(|p| p.get("protocolVersion")).and_then(|v| v.as_str());
                let version = asked.filter(|a| PROTOCOL_VERSIONS.contains(a)).unwrap_or(PROTOCOL_VERSIONS[0]);
                let mut tools = Map::new();
                tools.insert("listChanged".into(), Value::Bool(false));
                let mut caps = Map::new();
                caps.insert("tools".into(), Value::Object(tools));
                let mut info = Map::new();
                info.insert("name".into(), Value::String("astryx".into()));
                info.insert("title".into(), Value::String("Astryx CLI".into()));
                info.insert("version".into(), Value::String(self.version.clone()));
                let mut result = Map::new();
                result.insert("protocolVersion".into(), Value::String(version.into()));
                result.insert("capabilities".into(), Value::Object(caps));
                result.insert("serverInfo".into(), Value::Object(info));
                result.insert("instructions".into(), Value::String(self.instructions.clone()));
                Reply::Now(result_reply(id, Value::Object(result)))
            }
            "ping" => Reply::Now(result_reply(id, Value::Object(Map::new()))),
            "tools/list" => {
                let list: Vec<Value> = self
                    .tools
                    .iter()
                    .map(|t| {
                        let mut m = Map::new();
                        m.insert("name".into(), Value::String(t.name.clone()));
                        m.insert("title".into(), Value::String(t.title.clone()));
                        m.insert("description".into(), t.description.clone());
                        m.insert("inputSchema".into(), t.input_schema.clone());
                        Value::Object(m)
                    })
                    .collect();
                let mut result = Map::new();
                result.insert("tools".into(), Value::Array(list));
                Reply::Now(result_reply(id, Value::Object(result)))
            }
            "tools/call" => self.call_tool(id, params),
            other => Reply::Now(error_reply(id, METHOD_NOT_FOUND, &format!("Method not found: {other}"))),
        }
    }

    /// `receive(line)`: one line of input. A reply that runs a command
    /// comes later, from its own thread; the rest answer now, in order.
    fn receive(self: &Arc<Self>, line: &str, pending: &mut Vec<std::thread::JoinHandle<()>>) {
        if line.trim_matches(crate::cli::format::js_ws).is_empty() {
            return;
        }
        let message = match crate::js::jsonparse::parse(line) {
            Ok(m) => m,
            Err(_) => {
                self.send(&error_reply(Value::Null, PARSE_ERROR, "Parse error"));
                return;
            }
        };
        if let Value::Array(items) = &message {
            if items.is_empty() || !self.batches {
                let text = if self.batches { "Invalid request" } else { "This server takes one message at a time, not a batch" };
                self.send(&error_reply(Value::Null, INVALID_REQUEST, text));
                return;
            }
            let replies: Vec<Reply> = items.iter().map(|m| self.handle(m)).collect();
            let server = self.clone();
            let finish = move || {
                let done: Vec<Value> = replies.into_iter().filter_map(Reply::wait).collect();
                if !done.is_empty() {
                    server.send(&Value::Array(done));
                }
            };
            if items.iter().any(|m| m.get("method").and_then(|v| v.as_str()) == Some("tools/call")) {
                in_background(pending, finish);
            } else {
                finish();
            }
            return;
        }
        match self.handle(&message) {
            Reply::None => {}
            Reply::Now(v) => self.send(&v),
            Reply::Later(h) => {
                let server = self.clone();
                in_background(pending, move || {
                    if let Ok(Some(v)) = h.join() {
                        server.send(&v);
                    }
                });
            }
        }
    }
}

/// `runCommand(argv, {cwd, signal})`: run this binary once, with no input.
/// Under WASI the host runs it, to its end: nothing can stop it there.
#[cfg(target_os = "wasi")]
fn run_command(line: &CommandLine, _running: &Arc<Mutex<Running>>) -> Result<RunOutput, String> {
    let cmd = crate::host::process::Command { program: "", args: &line.argv, cwd: line.cwd.to_str(), env: &[], timeout: None, inherit_output: false };
    let out = crate::host::process::run_self(&cmd).map_err(|e| format!("{e:?}"))?;
    Ok(RunOutput {
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        exit_code: out.code,
    })
}

/// `runCommand(argv, {cwd, signal})`: run this binary once, with no input.
#[cfg(not(target_os = "wasi"))]
fn run_command(line: &CommandLine, running: &Arc<Mutex<Running>>) -> Result<RunOutput, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let child = std::process::Command::new(exe)
        .args(&line.argv)
        .current_dir(&line.cwd)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let (stdout_pipe, stderr_pipe) = {
        let mut r = running.lock().unwrap();
        let mut child = child;
        let pipes = (child.stdout.take(), child.stderr.take());
        r.child = Some(child);
        if r.aborted {
            let _ = r.child.as_mut().unwrap().kill();
        }
        pipes
    };
    let read_all = |pipe: Option<Box<dyn std::io::Read + Send>>| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut p) = pipe {
                let _ = p.read_to_end(&mut buf);
            }
            buf
        })
    };
    let out = read_all(stdout_pipe.map(|p| Box::new(p) as Box<dyn std::io::Read + Send>));
    let err = read_all(stderr_pipe.map(|p| Box::new(p) as Box<dyn std::io::Read + Send>));
    let stdout = out.join().unwrap_or_default();
    let stderr = err.join().unwrap_or_default();
    let status = {
        let mut r = running.lock().unwrap();
        r.child.as_mut().map(|c| c.wait()).transpose().map_err(|e| e.to_string())?
    };
    Ok(RunOutput {
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
        exit_code: status.and_then(|s| s.code()),
    })
}

/// Node readline's lines: split at `\r\n`, `\n` or `\r`.
fn lines_of(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\n' => {
                out.push(&text[start..i]);
                start = i + 1;
            }
            b'\r' => {
                out.push(&text[start..i]);
                if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                    i += 1;
                }
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    if start < bytes.len() {
        out.push(&text[start..]);
    }
    out
}

/// `serveMcp(...)`: answer each line of standard input until it closes,
/// then stop the commands still running and wait for the rest.
fn serve(server: Arc<Server>) {
    let mut reader = std::io::BufReader::new(std::io::stdin());
    let mut pending: Vec<std::thread::JoinHandle<()>> = Vec::new();
    let mut carry = String::new();
    let mut buf = Vec::new();
    loop {
        if reader.buffer().is_empty() && !stdin_ready() {
            let mut state = server.input.lock().unwrap();
            state.idle_after = Some(state.reads);
            server.input_changed.notify_all();
        }
        buf.clear();
        // Read up to a newline; a lone `\r` also ends a line, so split what
        // arrives the way readline does.
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        server.input.lock().unwrap().reads += 1;
        carry.push_str(&String::from_utf8_lossy(&buf));
        let ends_line = carry.ends_with('\n');
        let lines: Vec<String> = lines_of(&carry).into_iter().map(String::from).collect();
        let (complete, rest) = if ends_line || carry.ends_with('\r') { (lines, String::new()) } else { split_last(lines) };
        for line in complete {
            server.receive(&line, &mut pending);
        }
        carry = rest;
    }
    if !carry.is_empty() {
        for line in lines_of(&carry.clone()) {
            server.receive(line, &mut pending);
        }
    }
    {
        let mut state = server.input.lock().unwrap();
        state.closed = true;
        server.input_changed.notify_all();
    }
    for running in server.running.lock().unwrap().values() {
        let mut r = running.lock().unwrap();
        r.aborted = true;
        if let Some(child) = r.child.as_mut() {
            let _ = child.kill();
        }
    }
    for p in pending {
        let _ = p.join();
    }
}

/// Whether standard input has something to read now: input, or its end.
fn stdin_ready() -> bool {
    let mut fds = libc::pollfd { fd: 0, events: libc::POLLIN, revents: 0 };
    // SAFETY: one valid pollfd for the process's own standard input, and a
    // zero timeout, so poll returns at once.
    let n = unsafe { libc::poll(&mut fds, 1, 0) };
    n > 0
}

fn split_last(mut lines: Vec<String>) -> (Vec<String>, String) {
    let last = lines.pop().unwrap_or_default();
    (lines, last)
}

/// The `mcp` command.
pub fn run(inv: &Invocation, out: &mut Out) -> CmdResult {
    let docs_only = inv.flag("docsOnly");
    let manifest = crate::cli::builtin::build_manifest(&inv.cwd);
    let tools = match mcp_tools(&manifest, docs_only) {
        Ok(t) => t,
        Err(message) => return Err(out.fatal("Error", &message, None)),
    };
    let agent_text = project_agent_text(&inv.cwd);
    let instructions = mcp_instructions(&manifest, agent_text.as_deref(), docs_only);
    out.sync();
    let server = Arc::new(Server {
        tools,
        version: crate::cli::program::program_file().version.clone(),
        instructions,
        root: inv.cwd.clone(),
        batches: !docs_only,
        running: Mutex::new(HashMap::new()),
        output: Mutex::new(std::io::stdout()),
        input: Mutex::new(InputState::default()),
        input_changed: std::sync::Condvar::new(),
    });
    serve(server);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_as_commander_reads_them() {
        let f = parse_flags("-o, --out <path>");
        assert_eq!(f.long.as_deref(), Some("--out"));
        assert!(f.required);
        let f = parse_flags("--cdn [path]");
        assert!(f.optional && !f.required);
        let f = parse_flags("--set <names...>");
        assert!(f.variadic);
        assert!(parse_flags("-x").long.is_none());
    }

    #[test]
    fn readline_lines() {
        assert_eq!(lines_of("a\r\nb\rc\nd"), vec!["a", "b", "c", "d"]);
    }

    #[test]
    fn tools_cover_json_commands() {
        let manifest = crate::cli::builtin::build_manifest(&std::env::temp_dir());
        let tools = mcp_tools(&manifest, true).unwrap();
        let names: Vec<&str> = tools.iter().map(|t| t.name.as_str()).collect();
        assert!(names.contains(&"theme_list"));
        let docs = tools.iter().find(|t| t.name == "docs").unwrap();
        let line = command_line(docs, Some(&serde_json::json!({"topic": "tokens"})), Path::new("/")).unwrap();
        assert_eq!(line.argv, vec!["docs", "--json", "--", "tokens"]);
        assert!(command_line(docs, Some(&serde_json::json!({"nope": 1})), Path::new("/")).err().expect("an unknown input is an error").contains("takes no \"nope\" on this server"));
    }
}
