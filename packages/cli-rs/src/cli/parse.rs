//! Commander 12's parse, as the JS CLI configures it: `parseOptions`,
//! `_parseCommand`, dispatch, help and the parse errors, plus the hooks and
//! error shim `clients/cli/index.mjs` and `lib/json-shim.mjs` add.

use crate::cli::command::{Arg, CmdResult, ErrorOpts, Exit, Globals, Invocation, OptSource, OptValue, Out, Suggestion};
use crate::cli::program::{self, Node, OptSpec};
use crate::discovery::package_manager::quote_command_argument;
use crate::json::{Map, Value};
use indexmap::IndexMap;
use std::path::PathBuf;

/// One run's parse state.
pub struct Run {
    pub argv: Vec<String>,
    pub cwd: PathBuf,
    pub out: Out,
    /// Option values per command node (by full name), as `_optionValues`.
    pub values: IndexMap<String, IndexMap<String, OptValue>>,
    pub sources: IndexMap<String, IndexMap<String, OptSource>>,
    /// Each command's `args` (its operands, then the unknown words).
    pub command_args: IndexMap<String, Vec<String>>,
}

/// A Commander error on its way to `handleCommanderError`.
struct CommanderError {
    code: &'static str,
    message: String,
    exit_code: i32,
    /// The command Commander rejected the run for (its full name), as the
    /// shim's exitOverride records it.
    rejected: Option<String>,
}

type PResult<T> = Result<T, Stop>;

/// Why the parse stopped early.
enum Stop {
    /// `process.exit(code)` with output already written.
    Exit(i32),
    Commander(CommanderError),
}

impl From<Exit> for Stop {
    fn from(e: Exit) -> Self {
        Stop::Exit(e.0)
    }
}

fn maybe_option(arg: &str) -> bool {
    arg.len() > 1 && arg.starts_with('-')
}

fn default_value(o: &OptSpec) -> Option<OptValue> {
    o.default_value.as_ref().map(json_to_opt)
}

fn json_to_opt(v: &Value) -> OptValue {
    match v {
        Value::Bool(b) => OptValue::Bool(*b),
        Value::String(s) => OptValue::Str(s.clone()),
        Value::Array(a) => OptValue::List(a.iter().map(crate::cli::format::js_string).collect()),
        other => OptValue::Str(crate::cli::format::js_string(other)),
    }
}

impl Run {
    pub fn new(argv: Vec<String>, cwd: PathBuf) -> Run {
        let out = Out::new(false, cwd.clone());
        Run { argv, cwd, out, values: IndexMap::new(), sources: IndexMap::new(), command_args: IndexMap::new() }
    }

    fn argv_has_json(&self) -> bool {
        self.argv.iter().any(|a| a == "--json")
    }

    /// `jsonActive()` in the shim.
    fn json_active(&self) -> bool {
        self.out.json_mode || self.argv_has_json()
    }

    fn root_json(&self) -> bool {
        matches!(self.values.get("").and_then(|m| m.get("json")), Some(OptValue::Bool(true)))
    }

    fn init_defaults(&mut self, node: &Node) {
        let mut vals = IndexMap::new();
        let mut srcs = IndexMap::new();
        for o in &node.options {
            let key = o.attribute_name.clone();
            if o.negate {
                let positive = o.long.as_deref().unwrap_or("").replacen("--no-", "--", 1);
                if node.find_option(&positive).is_none() {
                    vals.insert(key.clone(), default_value(o).unwrap_or(OptValue::Bool(true)));
                    srcs.insert(key, OptSource::Default);
                }
            } else if let Some(d) = default_value(o) {
                vals.insert(key.clone(), d);
                srcs.insert(key, OptSource::Default);
            }
        }
        self.values.insert(node.full_name.clone(), vals);
        self.sources.insert(node.full_name.clone(), srcs);
    }

    fn error(&mut self, node: &Node, code: &'static str, message: String) -> Stop {
        Stop::Commander(CommanderError { code, message, exit_code: 1, rejected: Some(node.full_name.clone()) })
    }

    /// The `option:<name>` event: assign a value (val None = no value given).
    fn handle_option(&mut self, node: &Node, o: &OptSpec, val: Option<String>) -> PResult<()> {
        if node.full_name.is_empty() && o.long.as_deref() == Some("--version") && node.version.is_some() {
            // The version option prints and exits while parsing.
            let v = node.version.clone().unwrap_or_default();
            self.out.write(&format!("{v}\n"));
            return Err(Stop::Commander(CommanderError { code: "commander.version", message: v, exit_code: 0, rejected: Some(node.full_name.clone()) }));
        }
        let key = o.attribute_name.clone();
        let old = self.values.get(&node.full_name).and_then(|m| m.get(&key)).cloned();
        let new = match val {
            Some(v) => {
                if let Some(choices) = &o.choices {
                    if !choices.contains(&v) {
                        let msg = format!("error: option '{}' argument '{}' is invalid. Allowed choices are {}.", o.flags, v, choices.join(", "));
                        return Err(Stop::Commander(CommanderError { code: "commander.invalidArgument", message: msg, exit_code: 1, rejected: Some(node.full_name.clone()) }));
                    }
                    OptValue::Str(v)
                } else if o.collect {
                    let mut prev = match old {
                        Some(OptValue::List(l)) => l,
                        _ => Vec::new(),
                    };
                    prev.push(v);
                    OptValue::List(prev)
                } else if o.variadic {
                    let is_default = old.is_some() && old == default_value(o);
                    match old {
                        Some(OptValue::List(mut l)) if !is_default => {
                            l.push(v);
                            OptValue::List(l)
                        }
                        _ => OptValue::List(vec![v]),
                    }
                } else {
                    OptValue::Str(v)
                }
            }
            None => {
                if o.negate {
                    OptValue::Bool(false)
                } else if o.is_boolean() || o.optional {
                    OptValue::Bool(true)
                } else {
                    OptValue::Str(String::new())
                }
            }
        };
        self.values.entry(node.full_name.clone()).or_default().insert(key.clone(), new);
        self.sources.entry(node.full_name.clone()).or_default().insert(key, OptSource::Cli);
        Ok(())
    }

    /// `parseOptions(argv)`.
    fn parse_options(&mut self, node: &Node, argv: Vec<String>) -> PResult<(Vec<String>, Vec<String>)> {
        let mut operands: Vec<String> = Vec::new();
        let mut unknown: Vec<String> = Vec::new();
        let mut to_unknown = false;
        let mut args: std::collections::VecDeque<String> = argv.into();
        let mut active_variadic: Option<&OptSpec> = None;
        while let Some(arg) = args.pop_front() {
            if arg == "--" {
                if to_unknown {
                    unknown.push(arg);
                    unknown.extend(args.drain(..));
                } else {
                    operands.extend(args.drain(..));
                }
                break;
            }
            if let Some(o) = active_variadic {
                if !maybe_option(&arg) {
                    self.handle_option(node, o, Some(arg))?;
                    continue;
                }
            }
            active_variadic = None;
            if maybe_option(&arg) {
                if let Some(o) = node.find_option(&arg) {
                    if o.required {
                        match args.pop_front() {
                            None => {
                                return Err(self.error(node, "commander.optionMissingArgument", format!("error: option '{}' argument missing", o.flags)));
                            }
                            Some(v) => self.handle_option(node, o, Some(v))?,
                        }
                    } else if o.optional {
                        let v = if args.front().map(|a| !maybe_option(a)).unwrap_or(false) { args.pop_front() } else { None };
                        self.handle_option(node, o, v)?;
                    } else {
                        self.handle_option(node, o, None)?;
                    }
                    active_variadic = if o.variadic { Some(o) } else { None };
                    continue;
                }
            }
            let chars: Vec<char> = arg.chars().collect();
            if chars.len() > 2 && chars[0] == '-' && chars[1] != '-' {
                if let Some(o) = node.find_option(&format!("-{}", chars[1])) {
                    let rest: String = chars[2..].iter().collect();
                    if o.required || o.optional {
                        // combineFlagAndOptionalValue defaults to true.
                        self.handle_option(node, o, Some(rest))?;
                    } else {
                        self.handle_option(node, o, None)?;
                        args.push_front(format!("-{rest}"));
                    }
                    continue;
                }
            }
            if arg.starts_with("--") {
                if let Some(idx) = arg.find('=') {
                    if idx > 2 {
                        if let Some(o) = node.find_option(&arg[..idx]) {
                            if o.required || o.optional {
                                self.handle_option(node, o, Some(arg[idx + 1..].to_string()))?;
                                continue;
                            }
                        }
                    }
                }
            }
            if maybe_option(&arg) {
                to_unknown = true;
            }
            if to_unknown {
                unknown.push(arg);
            } else {
                operands.push(arg);
            }
        }
        Ok((operands, unknown))
    }

    /// `_parseCommand(operands, unknown)`.
    fn parse_command(&mut self, node: &'static Node, operands: Vec<String>, unknown: Vec<String>) -> PResult<()> {
        self.init_defaults_if_needed(node);
        let (ops2, unk) = self.parse_options(node, unknown)?;
        let mut operands = operands;
        operands.extend(ops2);
        let unknown = unk;
        let mut all_args = operands.clone();
        all_args.extend(unknown.iter().cloned());
        self.command_args.insert(node.full_name.clone(), all_args.clone());

        if let Some(first) = operands.first() {
            if let Some(sub) = node.find_command(first) {
                let rest = operands[1..].to_vec();
                return self.parse_command(sub, rest, unknown);
            }
        }
        if let Some(h) = &node.help_command {
            if operands.first().map(|s| s == &h.name).unwrap_or(false) {
                return self.dispatch_help_command(node, operands.get(1).cloned(), all_args);
            }
        }
        if !node.commands.is_empty() && all_args.is_empty() && !node.has_action {
            return self.help(node, true, &all_args);
        }
        self.output_help_if_requested(node, &unknown)?;
        // Mandatory options: none in this CLI's tree.
        let check_unknown = |run: &mut Run| -> PResult<()> {
            if let Some(flag) = unknown.first() {
                if !node.allow_unknown_option {
                    return Err(run.unknown_option(node, flag));
                }
            }
            Ok(())
        };
        if node.has_action {
            check_unknown(self)?;
            let processed = self.process_arguments(node, &all_args)?;
            return self.run_action(node, processed, all_args);
        }
        if !operands.is_empty() {
            if !node.commands.is_empty() {
                return Err(self.unknown_command(node, &all_args));
            }
            check_unknown(self)?;
            self.process_arguments(node, &all_args)?;
        } else if !node.commands.is_empty() {
            check_unknown(self)?;
            return self.help(node, true, &all_args);
        } else {
            check_unknown(self)?;
            self.process_arguments(node, &all_args)?;
        }
        Ok(())
    }

    fn init_defaults_if_needed(&mut self, node: &Node) {
        if !self.values.contains_key(&node.full_name) {
            self.init_defaults(node);
        }
    }

    fn dispatch_help_command(&mut self, node: &'static Node, name: Option<String>, all_args: Vec<String>) -> PResult<()> {
        // `resolveDeepHelp`: `help <group> <command> ...` prints the help of
        // the deepest command the words name.
        if node.full_name.is_empty() {
            let words: Vec<&String> = all_args.iter().skip(1).filter(|w| !w.starts_with('-')).collect();
            let mut target: &'static Node = node;
            for word in &words {
                match target.find_command(word) {
                    Some(next) => target = next,
                    None => break,
                }
            }
            if words.len() > 1 && !std::ptr::eq(target, node) {
                return self.help(target, false, &[]);
            }
        }
        let Some(name) = name else {
            return self.help(node, false, &all_args);
        };
        if let Some(sub) = node.find_command(&name) {
            return self.help(sub, false, &[]);
        }
        // `_dispatchSubcommand(name, [], ['--help'])` with no such command.
        self.help(node, true, &all_args)
    }

    fn output_help_if_requested(&mut self, node: &Node, unknown: &[String]) -> PResult<()> {
        if unknown.iter().any(|a| a == "-h" || a == "--help") {
            self.output_help(node, false, &[]);
            return Err(Stop::Commander(CommanderError { code: "commander.helpDisplayed", message: "(outputHelp)".into(), exit_code: 0, rejected: Some(node.full_name.clone()) }));
        }
        Ok(())
    }

    /// `outputHelp(context)` with the shim's JSON patch.
    pub fn output_help(&mut self, node: &Node, error: bool, cmd_args: &[String]) {
        if self.json_active() {
            if !self.out.json_handled {
                self.out.json_handled = true;
                let env = if error { help_error_envelope(node, cmd_args) } else { self.help_envelope(node) };
                self.out.print_json(&env);
            }
            return;
        }
        let text = program::full_help(node, &self.cwd);
        if error {
            self.out.ewrite(&text);
        } else {
            self.out.write(&text);
        }
    }

    /// `help(context)`: output help and exit.
    fn help(&mut self, node: &Node, error: bool, cmd_args: &[String]) -> PResult<()> {
        self.output_help(node, error, cmd_args);
        let mut code = self.out.exit_code;
        if code == 0 && error {
            code = 1;
        }
        Err(Stop::Commander(CommanderError { code: "commander.help", message: "(outputHelp)".into(), exit_code: code, rejected: Some(node.full_name.clone()) }))
    }

    fn help_envelope(&mut self, node: &Node) -> Value {
        let pm = program::doc_pm(&self.cwd);
        let q = program::qualified(&node.full_name);
        let base = crate::cli::bases::help_base();
        let off_core = base.as_ref().is_some_and(|b| !b.core);
        let mut data = Map::new();
        data.insert("command".into(), Value::String(q.clone()));
        data.insert("description".into(), Value::String(node.shown_description(off_core).get(&pm).to_string()));
        data.insert("usage".into(), Value::String(format!("{q} {}", node.usage_str()).trim().to_string()));
        let opts: Vec<Value> = node
            .options
            .iter()
            .filter(|o| crate::cli::bases::option_available(node, o, base.as_ref()))
            .map(|o| {
                let mut m = Map::new();
                m.insert("flags".into(), Value::String(o.flags.clone()));
                m.insert("description".into(), Value::String(o.shown_description(off_core).get(&pm).to_string()));
                if let Some(d) = &o.default_value {
                    m.insert("defaultValue".into(), d.clone());
                }
                if let Some(c) = &o.choices {
                    if !c.is_empty() {
                        m.insert("choices".into(), Value::Array(c.iter().cloned().map(Value::String).collect()));
                    }
                }
                Value::Object(m)
            })
            .collect();
        data.insert("options".into(), Value::Array(opts));
        let subs: Vec<Value> = node
            .commands
            .iter()
            .filter(|c| !c.hidden && crate::cli::bases::command_available(c, base.as_ref()))
            .map(|c| {
                let mut m = Map::new();
                m.insert("name".into(), Value::String(c.name.clone()));
                // Off Core, a group's listing reads its summary, as text help
                // does: its full description can name commands the base refuses.
                let description = if off_core && !c.summary.is_empty() { c.summary.clone() } else { c.shown_description(off_core).get(&pm).to_string() };
                m.insert("description".into(), Value::String(description));
                Value::Object(m)
            })
            .collect();
        data.insert("subcommands".into(), Value::Array(subs));
        let mut env = Map::new();
        env.insert("apiVersion".into(), Value::from(1));
        env.insert("type".into(), Value::String("help".into()));
        env.insert("data".into(), Value::Object(data));
        let mut meta = Map::new();
        meta.insert("answeredBy".into(), crate::cli::env::answered_by(&self.cwd));
        env.insert("meta".into(), Value::Object(meta));
        Value::Object(env)
    }

    fn unknown_option(&mut self, node: &Node, flag: &str) -> Stop {
        let mut suggestion = String::new();
        if flag.starts_with("--") {
            let mut candidates: Vec<String> = Vec::new();
            // Commander offers the options help lists: under a base other
            // than Core, not the ones the base leaves out.
            let base = crate::cli::bases::help_base();
            let mut cur = Some(node.full_name.clone());
            while let Some(name) = cur {
                let n = program::root().at(&name).expect("node");
                candidates.extend(n.options.iter().filter(|o| !o.hidden && crate::cli::bases::option_available(n, o, base.as_ref())).filter_map(|o| o.long.clone()));
                if n.find_option("--help").is_none() {
                    candidates.push("--help".into());
                }
                cur = if name.is_empty() { None } else { Some(name.rsplit_once(' ').map(|(a, _)| a.to_string()).unwrap_or_default()) };
            }
            suggestion = suggest_similar(flag, &candidates);
        }
        self.error(node, "commander.unknownOption", format!("error: unknown option '{flag}'{suggestion}"))
    }

    fn unknown_command(&mut self, node: &Node, all_args: &[String]) -> Stop {
        let name = all_args.first().cloned().unwrap_or_default();
        let mut candidates: Vec<String> = Vec::new();
        for c in node.commands.iter().filter(|c| !c.hidden) {
            candidates.push(c.name.clone());
            if let Some(a) = c.aliases.first() {
                candidates.push(a.clone());
            }
        }
        if let Some(h) = &node.help_command {
            candidates.push(h.name.clone());
        }
        let suggestion = suggest_similar(&name, &candidates);
        self.error(node, "commander.unknownCommand", format!("error: unknown command '{name}'{suggestion}"))
    }

    /// `_processArguments()` (with `_checkNumberOfArguments`).
    fn process_arguments(&mut self, node: &Node, args: &[String]) -> PResult<Vec<Arg>> {
        for (i, a) in node.args.iter().enumerate() {
            if a.required && args.get(i).is_none() {
                return Err(self.error(node, "commander.missingArgument", format!("error: missing required argument '{}'", a.name)));
            }
        }
        let last_variadic = node.args.last().map(|a| a.variadic).unwrap_or(false);
        if !last_variadic && args.len() > node.args.len() && !node.allow_excess_arguments {
            let expected = node.args.len();
            let s = if expected == 1 { "" } else { "s" };
            let for_sub = if node.full_name.is_empty() { String::new() } else { format!(" for '{}'", node.name) };
            return Err(self.error(node, "commander.excessArguments", format!("error: too many arguments{for_sub}. Expected {expected} argument{s} but got {}.", args.len())));
        }
        let mut out = Vec::new();
        for (i, a) in node.args.iter().enumerate() {
            if a.variadic {
                if i < args.len() {
                    out.push(Arg::Many(args[i..].to_vec()));
                } else {
                    match &a.default_value {
                        Some(Value::Array(v)) => out.push(Arg::Many(v.iter().map(crate::cli::format::js_string).collect())),
                        Some(Value::String(s)) => out.push(Arg::One(s.clone())),
                        _ => out.push(Arg::Many(Vec::new())),
                    }
                }
            } else if i < args.len() {
                out.push(Arg::One(args[i].clone()));
            } else {
                match &a.default_value {
                    Some(Value::String(s)) => out.push(Arg::One(s.clone())),
                    _ => out.push(Arg::Missing),
                }
            }
        }
        Ok(out)
    }

    fn globals(&self) -> Globals {
        let root = self.values.get("").cloned().unwrap_or_default();
        let b = |k: &str| matches!(root.get(k), Some(OptValue::Bool(true)));
        Globals {
            json: b("json"),
            dense: b("dense"),
            zh: b("zh"),
            lang: match root.get("lang") {
                Some(OptValue::Str(s)) => Some(s.clone()),
                _ => None,
            },
            detail: match root.get("detail") {
                Some(OptValue::Str(s)) => s.clone(),
                _ => "full".into(),
            },
        }
    }

    /// The preAction hooks, the action, the postAction hooks.
    fn run_action(&mut self, node: &'static Node, processed: Vec<Arg>, all_args: Vec<String>) -> PResult<()> {
        let json = self.root_json();
        // preAction: the --json gate.
        if json {
            self.out.json_mode = true;
            if !node.full_name.is_empty() && !node.json && !RENAMED_PATHS.contains(&node.full_name.as_str()) {
                self.out.json_handled = true;
                if !node.commands.is_empty() {
                    if let Some(word) = all_args.iter().find(|a| !a.starts_with('-')) {
                        load_project_unless_recorded(&self.cwd);
                        let names: Vec<String> = crate::cli::bases::served_subcommands(node).iter().map(|c| c.name.clone()).collect();
                        if node.full_name == "theme" || node.full_name == "experimental" {
                            let (message, sugg) = crate::cli::cli_error::theme_group_unknown_subcommand(&self.cwd, &node.full_name, word, &names);
                            self.out.cli_error(&message, ErrorOpts::code("ERR_UNKNOWN_SUBCOMMAND").suggestions(sugg))?;
                        }
                        let sugg = names.iter().map(|c| Suggestion::new(c.clone(), "available subcommand")).collect();
                        self.out.cli_error(&format!("unknown subcommand '{} {}'", node.full_name, word), ErrorOpts::code("ERR_UNKNOWN_SUBCOMMAND").suggestions(sugg))?;
                    }
                }
                let mut env = Map::new();
                env.insert("apiVersion".into(), Value::from(1));
                env.insert("error".into(), Value::String(format!("JSON output is not supported for the '{}' command", node.full_name)));
                env.insert("code".into(), Value::String("ERR_INVALID_OPTION".into()));
                self.out.print_json(&Value::Object(env));
                return Err(Stop::Exit(1));
            }
        }
        // preAction: load the project's integrations, so every printed
        // command uses the `cliCommand` they declare.
        load_project_unless_recorded(&self.cwd);
        // preAction: the one requirement check, before any command body.
        let given = crate::cli::bases::Given {
            options: self
                .sources
                .get(&node.full_name)
                .map(|m| node.options.iter().filter(|o| m.get(&o.attribute_name).map(|s| s.as_str()) == Some("cli")).filter_map(|o| o.long.clone()).collect())
                .unwrap_or_default(),
            args: processed
                .iter()
                .map(|a| match a {
                    Arg::One(s) => Some(s.clone()),
                    _ => None,
                })
                .collect(),
            argv: &self.argv,
            cwd: &self.cwd,
        };
        if let Some(code) = crate::cli::bases::check_run(node, given, &mut self.out) {
            return Err(Stop::Exit(code));
        }
        // preAction: decide the setup reminder.
        let reminder = crate::cli::nudge::decide(&self.cwd, &node.name, json);
        crate::cli::nudge::remind_setup(reminder, &mut self.out);
        let inv = Invocation {
            name: node.full_name.clone(),
            args: processed,
            extra_args: all_args.iter().skip(node.args.len()).cloned().collect(),
            opts: self.values.get(&node.full_name).cloned().unwrap_or_default(),
            opt_sources: self.sources.get(&node.full_name).cloned().unwrap_or_default(),
            parent_opts: ancestors(&node.full_name).into_iter().map(|a| (a.clone(), self.values.get(&a).cloned().unwrap_or_default())).collect(),
            parent_sources: ancestors(&node.full_name).into_iter().map(|a| (a.clone(), self.sources.get(&a).cloned().unwrap_or_default())).collect(),
            all_args: all_args.clone(),
            globals: self.globals(),
            cwd: self.cwd.clone(),
            cli_root: crate::cli::env::cli_root(),
            argv: self.argv.clone(),
        };
        let res: CmdResult = if let Some(h) = crate::commands::handler(&node.full_name) {
            h(&inv, &mut self.out)
        } else if let Some(h) = crate::cli::builtin::handler(&node.full_name) {
            h(&inv, &mut self.out)
        } else {
            self.out.eprintln(&format!("astryx-rs: not cloned yet: {}", node.full_name));
            Err(Exit(crate::cli::NOT_CLONED))
        };
        res?;
        // postAction: an envelope must have been printed.
        if json && !self.out.json_handled {
            let mut env = Map::new();
            env.insert("apiVersion".into(), Value::from(1));
            env.insert("error".into(), Value::String(format!("Internal: '{}' completed without emitting a JSON envelope", node.full_name)));
            env.insert("code".into(), Value::String("ERR_UNKNOWN".into()));
            self.out.print_json(&Value::Object(env));
            return Err(Stop::Exit(1));
        }
        Ok(())
    }

    /// `handleCommanderError`.
    fn handle_commander_error(&mut self, e: CommanderError) -> i32 {
        if matches!(e.code, "commander.helpDisplayed" | "commander.help" | "commander.version") {
            return e.exit_code;
        }
        let rejected: Option<&'static Node> = e.rejected.as_deref().and_then(|n| program::root().at(n));
        if e.code == "commander.unknownOption" {
            if let Some(group) = rejected {
                let chain = crate::cli::stray::path_of(group);
                if !group.commands.is_empty() && chain.len() >= 2 && chain[..2].join(" ") == "experimental theme" {
                    if let Some(code) = self.experimental_theme_group_option(&e, group, &chain) {
                        return code;
                    }
                }
            }
            if let Some(node) = rejected {
                return self.answer_stray_option(&e, node);
            }
        }
        if e.code == "commander.missingArgument" {
            if let Some(node) = rejected {
                if let Some(answer) = crate::cli::stray::parent_of(node).and_then(|p| bare_subcommand_of(&p.full_name)) {
                    return self.answer_bare_missing_argument(&e, node, answer);
                }
            }
        }
        let read = if matches!(e.code, "commander.optionMissingArgument" | "commander.excessArguments") { rejected.and_then(|r| self.unknown_option_reader(r, e.code)) } else { None };
        self.finish_parse_error(&e, e.code, read, None)
    }

    /// The theme editor's reader for an option its commands do not take,
    /// or one given no value (`unknownOptionReader`).
    fn unknown_option_reader(&self, cmd: &Node, code: &str) -> Option<crate::cli::stray::Answer> {
        let hooks = crate::commands::EDITOR_HOOKS?;
        (hooks.unknown_option_reader)(cmd, code, &self.argv, &self.cwd).map(|(message, suggestions)| crate::cli::stray::Answer { message, suggestions })
    }

    /// `typedOptions(cmd)`: the options given on the command line, as typed.
    fn typed_options(&self, cmd: &Node) -> String {
        typed_options_of(cmd, self.values.get(&cmd.full_name), self.sources.get(&cmd.full_name))
    }

    /// `editorMissingSuggestions(cmd)`.
    fn editor_missing_suggestions(&self, cmd: &Node) -> Vec<Suggestion> {
        let given: Vec<String> = self.command_args.get(&cmd.full_name).cloned().unwrap_or_default();
        editor_missing_suggestions(&self.cwd, cmd, &given, &self.typed_options(cmd))
    }

    /// `editorMissingMessage(err, message)`: what the command takes and the
    /// words it was given, in order.
    fn editor_missing_message(&self, cmd: &Node, message: &str) -> String {
        let shown: Vec<String> = cmd.args.iter().filter(|a| a.required).map(|a| format!("<{}>", a.name)).collect();
        let missing = message.split('\'').nth(1).filter(|m| !m.is_empty() && message.matches('\'').count() >= 2);
        let given: Vec<String> = self.command_args.get(&cmd.full_name).cloned().unwrap_or_default();
        let was = if given.is_empty() {
            "was given none".to_string()
        } else {
            format!("was given {} ({}), read as {}", given.len(), given.join(" "), shown.iter().take(given.len()).cloned().collect::<Vec<_>>().join(" "))
        };
        let what = match missing {
            Some(m) => format!("<{m}>"),
            None => "an argument".to_string(),
        };
        format!("{} takes {}, and {was}: {what} is missing.", cmd.name, shown.join(" "))
    }

    /// `calledBare(cmd)`: no arguments, and no options given except the
    /// program's own.
    fn called_bare(&self, cmd: &Node) -> bool {
        let words = self.command_args.get(&cmd.full_name).map(|a| a.is_empty()).unwrap_or(true);
        if !words {
            return false;
        }
        let mut node = Some(cmd);
        while let Some(n) = node.filter(|n| !n.full_name.is_empty()) {
            let given = self.sources.get(&n.full_name).map(|m| m.values().any(|s| *s == OptSource::Cli)).unwrap_or(false);
            if given {
                return false;
            }
            node = crate::cli::stray::parent_of(n);
        }
        true
    }

    /// `answerBareMissingArgument`: when the subcommand was called bare and
    /// its group answers in its place, that answer is the run's result and
    /// the run succeeds; else the error, with the group's suggestion.
    fn answer_bare_missing_argument(&mut self, e: &CommanderError, cmd: &'static Node, answer: crate::cli::command::BareSubcommand) -> i32 {
        let refuses = cmd.outside_project.as_ref().and_then(|v| v.as_str()) == Some("refuse") && is_outside_any_package(&self.cwd);
        if !self.called_bare(cmd) || refuses {
            return self.finish_parse_error(e, e.code, None, None);
        }
        let json = self.json_active();
        self.out.json_mode = self.out.json_mode || self.root_json() || self.argv_has_json();
        match answer(cmd, &self.cwd.clone(), json, &mut self.out) {
            crate::cli::command::BareAnswer::Result => 0,
            crate::cli::command::BareAnswer::Suggestion(s) => {
                let mut suggestions = self.usage_suggestion(e, e.code).unwrap_or_default();
                suggestions.push(if json { s } else { Suggestion { name: crate::cli::env::format_cli_command_at(&self.cwd, &s.name), reason: s.reason } });
                let read = crate::cli::stray::Answer { message: strip_error_prefix(&e.message), suggestions };
                self.finish_parse_error(e, e.code, Some(read), None)
            }
        }
    }

    /// An experimental theme group given options: typed before one of its
    /// subcommands, typed with no subcommand, or after a word it does not
    /// have. None when the words are none of these.
    fn experimental_theme_group_option(&mut self, e: &CommanderError, group: &'static Node, chain: &[String]) -> Option<i32> {
        use crate::cli::group_words::{options_before_subcommand, options_without_subcommand, unknown_group_word};
        let argv = self.argv.clone();
        let inv = crate::cli::env::cli_invocation(&self.cwd);
        if let Some(early) = options_before_subcommand(group, &argv, &inv) {
            let help = format!("{inv} {} --help", early.sub);
            let message = if !early.dropped.is_empty() {
                format!("{} {} typed before {}, which takes no such option.", early.dropped.join(", "), if early.dropped.len() > 1 { "are" } else { "is" }, early.sub)
            } else {
                format!(
                    "{} {} after the subcommand: {} takes {} there.",
                    early.moved.join(", "),
                    if early.moved.len() > 1 { "go" } else { "goes" },
                    early.sub,
                    if early.moved.len() > 1 { "them" } else { "it" }
                )
            };
            let reason = if !early.dropped.is_empty() {
                let with = if early.moved.is_empty() { String::new() } else { format!(", with {} after the subcommand", early.moved.join(", ")) };
                format!("do this instead: without {}{with}", early.dropped.join(", "))
            } else {
                "do this instead: the options after the subcommand".to_string()
            };
            let answer = crate::cli::stray::Answer { message, suggestions: vec![Suggestion::new(early.line, reason), Suggestion::new(help, "the options it takes")] };
            return Some(self.finish_parse_error(e, e.code, Some(answer), None));
        }
        if let Some(bare) = options_without_subcommand(group, &argv) {
            let these = bare.typed.join(" ");
            let many = bare.typed.len() > 1;
            let message = if !bare.takers.is_empty() {
                let names: Vec<&str> = bare.takers.iter().map(|c| c.name.as_str()).collect();
                format!(
                    "{} {} typed with no subcommand of {}; {} {} {}.",
                    bare.typed.join(", "),
                    if many { "are" } else { "is" },
                    bare.group,
                    names.join(", "),
                    if bare.takers.len() > 1 { "take" } else { "takes" },
                    if many { "them" } else { "it" }
                )
            } else {
                format!("{} needs a subcommand, and none of its subcommands takes {}.", bare.group, bare.typed.join(", "))
            };
            let mut suggestions: Vec<Suggestion> = bare
                .takers
                .iter()
                .take(3)
                .map(|c| {
                    if c.args.iter().any(|a| a.required) {
                        Suggestion::new(format!("{inv} {} {} --help", bare.group, c.name), format!("{} takes {these}; what else it needs", c.name))
                    } else {
                        Suggestion::new(format!("{inv} {} {} {these}", bare.group, c.name), format!("do this instead: {} with {these}", c.name))
                    }
                })
                .collect();
            suggestions.push(Suggestion::new(format!("{inv} {} --help", bare.group), "its subcommands"));
            return Some(self.finish_parse_error(e, e.code, Some(crate::cli::stray::Answer { message, suggestions }), None));
        }
        if let Some(word) = unknown_group_word(group, &argv) {
            let names: Vec<String> = crate::cli::bases::served_subcommands(group).iter().map(|c| c.name.clone()).collect();
            let joined = chain.join(" ");
            let suggestions = crate::cli::cli_error::unknown_subcommand_suggestions(&format!("{inv} {joined}"), &word, &names, Vec::new());
            let answer = crate::cli::stray::Answer { message: format!("unknown subcommand '{joined} {word}'"), suggestions };
            return Some(self.finish_parse_error(e, UNKNOWN_SUBCOMMAND, Some(answer), None));
        }
        None
    }

    /// `answerStrayOption`: the answer to an option a command does not take.
    fn answer_stray_option(&mut self, e: &CommanderError, rejected: &'static Node) -> i32 {
        let words = self.argv.clone();
        let message = strip_error_prefix(&e.message);
        if rejected.full_name.is_empty() {
            use crate::cli::unknown_command::{answer_here, first_word};
            let stray = crate::cli::stray::unknown_option_word(&e.message).unwrap_or_default();
            let before = match words.iter().position(|w| *w == stray) {
                Some(at) => &words[..at],
                None => &words[..],
            };
            let first = first_word(before, rejected);
            let cleaned = crate::cli::stray::without_stray(&words, &stray, &rejected.options);
            if first.filter(|f| !rejected.commands.iter().any(|c| c.name == f.word)).is_some() {
                let with_run = |a: Option<crate::cli::unknown_command::Answer>| {
                    a.filter(|a| !a.fallback && a.suggestions.iter().any(|(n, _)| !a.near.as_ref().map(|near| near.contains(n)).unwrap_or(false)))
                };
                let answer = with_run(answer_here(&words, &self.cwd)).or_else(|| answer_here(&cleaned, &self.cwd));
                let read = answer.map(|a| {
                    let near = a.near.clone().unwrap_or_default();
                    let mut suggestions: Vec<Suggestion> = a
                        .suggestions
                        .iter()
                        .filter(|(n, _)| !near.contains(n))
                        .map(|(n, r)| Suggestion::new(if n.starts_with("astryx ") { crate::cli::env::format_cli_command_at(&self.cwd, n) } else { n.clone() }, r.clone()))
                        .collect();
                    if a.near.is_some() {
                        suggestions.push(Suggestion::new(crate::cli::env::format_cli_command_at(&self.cwd, &a.help.0), a.help.1.clone()));
                    }
                    crate::cli::stray::Answer { message: a.message.clone(), suggestions }
                });
                return self.finish_parse_error(e, e.code, read, Some("ERR_UNKNOWN_COMMAND"));
            }
        }
        let answer = self.unknown_option_reader(rejected, e.code).or_else(|| crate::cli::stray::stray_option_answer(rejected, &message, &words, &self.cwd));
        self.finish_parse_error(e, e.code, answer, None)
    }

    /// The rest of `handleCommanderError` for a parse failure: the message
    /// and suggestions written, and the exit code.
    fn finish_parse_error(&mut self, e: &CommanderError, code: &str, read: Option<crate::cli::stray::Answer>, error_code: Option<&str>) -> i32 {
        let suggestions: Option<Vec<Suggestion>> = match &read {
            Some(a) => Some(a.suggestions.clone()),
            None => self.usage_suggestion(e, code),
        };
        let editor = e.rejected.as_deref().and_then(|n| program::root().at(n)).filter(|c| is_editor_command(c));
        let cleaned = match (&read, editor) {
            (Some(a), _) => a.message.clone(),
            (None, Some(cmd)) if code == "commander.missingArgument" && suggestions.as_ref().map(|s| s.len()) == Some(2) => self.editor_missing_message(cmd, &e.message),
            _ => strip_error_prefix(&e.message),
        };
        if self.json_active() {
            if !self.out.json_handled {
                self.out.json_handled = true;
                let code = error_code.unwrap_or_else(|| commander_code_to_error_code(code, &cleaned));
                let env = crate::cli::command::error_envelope(&cleaned, suggestions.as_deref().unwrap_or(&[]), code, None);
                self.out.print_json(&env);
            }
        } else {
            self.out.ewrite(&format!("Error: {cleaned}\n"));
            if let Some(s) = suggestions.as_ref().and_then(|s| s.first()) {
                let lead = if s.reason.as_deref() == Some("usage") { "Usage" } else { "Run" };
                self.out.ewrite(&format!("{lead}: {}\n", s.name));
            }
            if let Some(s) = suggestions.as_ref().and_then(|s| s.get(1)) {
                self.out.ewrite(&format!("Run: {}\n", s.name));
            }
        }
        if e.exit_code == 0 {
            1
        } else {
            e.exit_code
        }
    }

    /// `usageSuggestion(err, code)`: the usage line of the rejected command,
    /// for an option given without its value.
    fn usage_suggestion(&self, e: &CommanderError, code: &str) -> Option<Vec<Suggestion>> {
        let cmd = program::root().at(e.rejected.as_deref()?)?;
        let mut parts = vec![program::root().name.clone()];
        parts.extend(crate::cli::stray::path_of(cmd));
        let words = parts[1..].join(" ");
        let experimental_theme = parts.len() >= 3 && parts[1..3].join(" ") == "experimental theme";
        if code == "commander.missingArgument" && experimental_theme && parts.get(3).map(|p| p == "editor" || p == "preview").unwrap_or(false) {
            return Some(self.editor_missing_suggestions(cmd));
        }
        if code == "commander.missingArgument" && experimental_theme {
            let invocation = crate::cli::env::cli_invocation(&self.cwd);
            return Some(vec![
                Suggestion::new(format!("{invocation} {words} {}", cmd.usage_str()).trim().to_string(), "usage"),
                Suggestion::new(format!("{invocation} {words} --help"), "what each argument is"),
            ]);
        }
        if code != "commander.optionMissingArgument" {
            return None;
        }
        let flags = option_argument_missing_flags(&e.message);
        let option = flags.as_deref().and_then(long_with_value);
        let usage = match option {
            Some(o) => cmd.usage_str().replacen("[options]", &format!("{o} [options]"), 1),
            None => cmd.usage_str(),
        };
        Some(vec![Suggestion::new(format!("{} {usage}", parts.join(" ")).trim().to_string(), "usage")])
    }
}

/// `/option '([^']+)' argument missing/`: the option's flags.
fn option_argument_missing_flags(message: &str) -> Option<String> {
    let mut from = 0;
    while let Some(i) = message[from..].find("option '") {
        let start = from + i + "option '".len();
        if let Some(end) = message[start..].find('\'') {
            if end > 0 && message[start + end..].starts_with("' argument missing") {
                return Some(message[start..start + end].to_string());
            }
        }
        from = start;
    }
    None
}

/// `/--[\w-]+(?:\s+[<[][^>\]]*[>\]])?/`: the long flag and its value.
fn long_with_value(flags: &str) -> Option<String> {
    let re = regress::Regex::new(r"--[\w-]+(?:\s+[<\[][^>\]]*[>\]])?").ok()?;
    re.find(flags).map(|m| flags[m.range()].to_string())
}

/// `Project.load(cwd)` when this process has not loaded the project yet;
/// a project that cannot load is the command's to report.
fn load_project_unless_recorded(cwd: &std::path::Path) {
    let c = cwd.to_string_lossy();
    if crate::discovery::package_manager::has_recorded_project(Some(&c)) {
        return;
    }
    let _ = crate::discovery::project::Project::load(&c);
}

/// `commandsForArgs(program, argv)` is empty: `scanRootArgs` reads only
/// root options, none unknown, no operand, and `--version` among them.
fn prints_version_only(argv: &[String], options: &[program::OptSpec]) -> bool {
    let mut version = false;
    let mut i = 0;
    while i < argv.len() {
        let arg = &argv[i];
        if arg.encode_utf16().count() < 2 || !arg.starts_with('-') {
            return false;
        }
        let equals = if arg.starts_with("--") { arg.find('=') } else { None };
        let flag = equals.map_or(arg.as_str(), |e| &arg[..e]);
        let Some(option) = options.iter().find(|o| o.long.as_deref() == Some(flag) || o.short.as_deref() == Some(flag)) else { return false };
        let takes_value = option.required || option.optional;
        if equals.is_some() && !takes_value {
            return false;
        }
        let next = argv.get(i + 1);
        if equals.is_none() {
            if option.required && next.is_some() {
                i += 1;
            } else if option.optional && next.is_some_and(|n| !(n.encode_utf16().count() > 1 && n.starts_with('-'))) {
                i += 1;
            }
        }
        if option.long.as_deref() == Some("--version") {
            version = true;
        }
        i += 1;
    }
    version
}

/// `loadProjectDebugHandler()`: load the project before parsing when its
/// config mentions `debug` or `integrations`.
fn load_project_debug_handler(cwd: &std::path::Path) {
    let c = cwd.to_string_lossy();
    let Ok(Some(config)) = crate::discovery::project::find_config_path(&c) else { return };
    let Ok(text) = std::fs::read_to_string(&config) else { return };
    if !text.contains("debug") && !text.contains("integrations") {
        return;
    }
    let _ = crate::discovery::project::Project::load(&c);
}

fn ancestors(full_name: &str) -> Vec<String> {
    let parts: Vec<&str> = full_name.split(' ').filter(|p| !p.is_empty()).collect();
    let mut v = vec![String::new()];
    for i in 1..parts.len() {
        v.push(parts[..i].join(" "));
    }
    if parts.is_empty() {
        v.clear();
    }
    v
}

fn strip_error_prefix(m: &str) -> String {
    let lower = m.to_ascii_lowercase();
    if lower.starts_with("error:") {
        m[6..].trim_start_matches(crate::cli::format::js_ws).to_string()
    } else {
        m.to_string()
    }
}

/// Old names of renamed commands (`RENAMED_PATHS`): they answer --json
/// with the moved error's envelope.
const RENAMED_PATHS: &[&str] = &["experimental render"];

/// `isEditorCommand`: a theme editor or preview command, whose
/// missing-argument message names what was given.
fn is_editor_command(cmd: &Node) -> bool {
    let parts = crate::cli::stray::path_of(cmd);
    parts.len() >= 3 && parts[..2].join(" ") == "experimental theme" && (parts[2] == "editor" || parts[2] == "preview")
}

/// The answer a group registers for its subcommands called bare.
fn bare_subcommand_of(group: &str) -> Option<crate::cli::command::BareSubcommand> {
    crate::commands::BARE_SUBCOMMANDS.iter().find(|(g, _)| *g == group).map(|(_, a)| *a)
}

/// `isOutsideAnyPackage(cwd)`: outside a project, with no package.json in
/// the folder or above it.
fn is_outside_any_package(cwd: &std::path::Path) -> bool {
    if !crate::discovery::release::is_outside_project(&cwd.to_string_lossy()) {
        return false;
    }
    !cwd.ancestors().any(|d| d.join("package.json").exists())
}

/// A group given a word that is none of its subcommands.
const UNKNOWN_SUBCOMMAND: &str = "astryx.unknownSubcommand";

fn commander_code_to_error_code(code: &str, message: &str) -> &'static str {
    match code {
        "commander.unknownCommand" => "ERR_UNKNOWN_COMMAND",
        "commander.unknownOption" => "ERR_INVALID_OPTION",
        UNKNOWN_SUBCOMMAND => "ERR_UNKNOWN_SUBCOMMAND",
        "commander.missingArgument" | "commander.optionMissingArgument" | "commander.missingMandatoryOptionValue" => "ERR_MISSING_ARGUMENT",
        "commander.excessArguments" => "ERR_INVALID_ARGUMENT",
        "commander.invalidArgument" | "commander.invalidOptionArgument" => {
            if has_word_flag(message, "--lang") {
                "ERR_INVALID_LANG"
            } else if has_word_flag(message, "--detail") {
                "ERR_INVALID_DETAIL"
            } else {
                "ERR_INVALID_ARGUMENT"
            }
        }
        _ => "ERR_UNKNOWN",
    }
}

/// `/--flag\b/.test(message)`.
fn has_word_flag(message: &str, flag: &str) -> bool {
    let mut start = 0;
    while let Some(i) = message[start..].find(flag) {
        let end = start + i + flag.len();
        let next = message[end..].chars().next();
        if !next.map(|c| c.is_ascii_alphanumeric() || c == '_').unwrap_or(false) {
            return true;
        }
        start = end;
    }
    false
}

/// `buildHelpErrorEnvelope(cmd)`.
fn help_error_envelope(node: &Node, cmd_args: &[String]) -> Value {
    let base = crate::cli::bases::help_base();
    let available: Vec<String> = node
        .commands
        .iter()
        .filter(|c| !c.hidden && c.name != "help" && crate::cli::bases::command_available(c, base.as_ref()))
        .map(|c| c.name.clone())
        .collect();
    if node.full_name.is_empty() {
        let requested = cmd_args.get(1);
        let msg = match requested {
            Some(r) => format!("unknown command '{r}'"),
            None => "unknown command".into(),
        };
        let sugg: Vec<Suggestion> = available.iter().map(|n| Suggestion::new(n.clone(), "available command")).collect();
        return crate::cli::command::error_envelope(&msg, &sugg, "ERR_UNKNOWN_COMMAND", None);
    }
    let group = &node.full_name;
    let sugg: Vec<Suggestion> = available.iter().map(|n| Suggestion::new(format!("{group} {n}"), "available subcommand")).collect();
    crate::cli::command::error_envelope(&format!("'{group}' needs a subcommand"), &sugg, "ERR_MISSING_ARGUMENT", None)
}

fn utf16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// Commander's `editDistance` (optimal string alignment), in UTF-16 units.
fn edit_distance(a: &[u16], b: &[u16]) -> usize {
    let max_distance = 3usize;
    if a.len().abs_diff(b.len()) > max_distance {
        return a.len().max(b.len());
    }
    let mut d = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for j in 0..=b.len() {
        d[0][j] = j;
    }
    for j in 1..=b.len() {
        for i in 1..=a.len() {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            d[i][j] = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(d[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d[i][j] = d[i][j].min(d[i - 2][j - 2] + 1);
            }
        }
    }
    d[a.len()][b.len()]
}

/// Commander's `suggestSimilar`.
pub fn suggest_similar(word: &str, candidates: &[String]) -> String {
    if candidates.is_empty() {
        return String::new();
    }
    let mut uniq: Vec<String> = Vec::new();
    for c in candidates {
        if !uniq.contains(c) {
            uniq.push(c.clone());
        }
    }
    let searching_options = word.starts_with("--");
    let (word, cands): (String, Vec<String>) = if searching_options {
        (word[2..].to_string(), uniq.iter().map(|c| c.chars().skip(2).collect()).collect())
    } else {
        (word.to_string(), uniq)
    };
    let w = utf16(&word);
    let mut similar: Vec<String> = Vec::new();
    let mut best = 3usize;
    for c in &cands {
        let cu = utf16(c);
        if cu.len() <= 1 {
            continue;
        }
        let distance = edit_distance(&w, &cu);
        let length = w.len().max(cu.len());
        let similarity = (length as f64 - distance as f64) / length as f64;
        if similarity > 0.4 {
            if distance < best {
                best = distance;
                similar = vec![c.clone()];
            } else if distance == best {
                similar.push(c.clone());
            }
        }
    }
    // localeCompare on plain ASCII flag/command names.
    similar.sort_by(|a, b| crate::cli::collate::locale_compare(a, b));
    if searching_options {
        similar = similar.into_iter().map(|c| format!("--{c}")).collect();
    }
    match similar.len() {
        0 => String::new(),
        1 => format!("\n(Did you mean {}?)", similar[0]),
        _ => format!("\n(Did you mean one of {}?)", similar.join(", ")),
    }
}

/// Parse and run once. Returns the output and the exit code.
pub fn run(argv: Vec<String>, cwd: PathBuf) -> (Out, i32) {
    run_live(argv, cwd, false)
}

/// [`run`], writing to the real streams as it goes when `live`.
pub fn run_live(argv: Vec<String>, cwd: PathBuf, live: bool) -> (Out, i32) {
    let mut run = Run::new(argv.clone(), cwd);
    run.out.live = live;
    run.out.raw_json = argv.iter().any(|a| a == "--json");
    if let Some(line) = crate::cli::release::start_notice(&run.cwd, &argv) {
        run.out.eprintln(&line);
    }
    // The base every project load reads.
    crate::bases::set_requested_base(crate::cli::bases::requested_in(&argv).as_deref());
    load_project_debug_handler(&run.cwd);
    let help = argv.iter().any(|a| a == "--help" || a == "-h") || argv.first().map(|a| a == "help").unwrap_or(false);
    if help {
        load_project_unless_recorded(&run.cwd);
    }
    // `readsCore()`: every run but one that only prints the version loads
    // the project where an integration can load, or where `--base` names a
    // package other than Core, to see which base it reads; so a parse
    // error's suggestions use the `cliCommand` it declares too.
    if !prints_version_only(&argv, &program::root().options) {
        crate::cli::bases::load_project_for_base(&run.cwd);
    }
    if let Some(code) = crate::cli::bases::refuse_help_without_base(&argv, &mut run.out) {
        return (run.out, code);
    }
    // `--version --json` answers before Commander parses.
    if (argv.iter().any(|a| a == "--version" || a == "-V")) && argv.iter().any(|a| a == "--json") {
        let mut data = Map::new();
        data.insert("version".into(), Value::String(program::program_file().version.clone()));
        let mut env = Map::new();
        env.insert("apiVersion".into(), Value::from(1));
        env.insert("type".into(), Value::String("version".into()));
        env.insert("data".into(), Value::Object(data));
        let mut meta = Map::new();
        meta.insert("answeredBy".into(), crate::cli::env::answered_by(&run.cwd));
        env.insert("meta".into(), Value::Object(meta));
        run.out.print_json(&Value::Object(env));
        return (run.out, 0);
    }
    let root = program::root();
    let result = run.parse_command(root, Vec::new(), argv);
    let code = match result {
        Ok(()) => run.out.exit_code,
        Err(Stop::Exit(c)) => c,
        Err(Stop::Commander(e)) => run.handle_commander_error(e),
    };
    (run.out, code)
}

/// Print help for a command as `cmd.outputHelp()` does (for group actions).
pub fn output_help_for(full_name: &str, out: &mut Out, argv: &[String], cwd: &std::path::Path) {
    let node = program::root().at(full_name).expect("known command");
    let mut run = Run::new(argv.to_vec(), cwd.to_path_buf());
    run.out.json_mode = out.json_mode;
    std::mem::swap(&mut run.out, out);
    run.output_help(node, false, &[]);
    std::mem::swap(&mut run.out, out);
}

/// `cmd.help()`: print help and stop (exit code `process.exitCode || 0`).
pub fn help_for(full_name: &str, out: &mut Out, argv: &[String], cwd: &std::path::Path) -> CmdResult {
    output_help_for(full_name, out, argv, cwd);
    Err(Exit(out.exit_code))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn option_sources_follow_commander() {
        let root = program::root();
        let mut run = Run::new(vec![], std::env::temp_dir());
        run.init_defaults(root);
        assert_eq!(run.sources[""].get("detail"), Some(&OptSource::Default));
        let _ = run.parse_options(root, vec!["docs".into(), "--detail".into(), "full".into()]);
        assert_eq!(run.sources[""].get("detail"), Some(&OptSource::Cli));
        assert_eq!(run.values[""].get("detail"), Some(&OptValue::Str("full".into())));
    }
}

/// `typedOptions(cmd)`: the options given on the command line, as typed
/// (`values` and `sources` are the command's own).
pub fn typed_options_of(cmd: &Node, values: Option<&IndexMap<String, OptValue>>, sources: Option<&IndexMap<String, OptSource>>) -> String {
    let mut out: Vec<String> = Vec::new();
    for opt in &cmd.options {
        let key = &opt.attribute_name;
        if sources.and_then(|s| s.get(key)) != Some(&OptSource::Cli) {
            continue;
        }
        let flag = opt.long.clone().or_else(|| opt.short.clone()).unwrap_or_default();
        match values.and_then(|v| v.get(key)) {
            Some(OptValue::Bool(_)) => out.push(flag),
            Some(OptValue::List(list)) => out.extend(list.iter().map(|v| format!("{flag} {}", quote_command_argument(v)))),
            Some(OptValue::Str(v)) => out.push(format!("{flag} {}", quote_command_argument(v))),
            _ => {}
        }
    }
    out.join(" ")
}

/// `editorMissingSuggestions(cmd)`: the theme editor's usage and help
/// for a missing argument; a line that names the missing word keeps the
/// options typed.
pub fn editor_missing_suggestions(cwd: &std::path::Path, cmd: &Node, given: &[String], typed: &str) -> Vec<Suggestion> {
    let words = crate::cli::stray::path_of(cmd).join(" ");
    let invocation = crate::cli::env::cli_invocation(cwd);
    let typed = typed.to_string();
    let with_typed = |line: String| if typed.is_empty() { line } else { format!("{line} {typed}") };
    let help = Suggestion::new(format!("{invocation} {words} --help"), "what each argument is");
    let wants: Vec<&program::ArgSpec> = cmd.args.iter().filter(|a| a.required).collect();
    let given: Vec<String> = given.to_vec();
    let themes_here = |cwd: &std::path::Path| crate::commands::EDITOR_HOOKS.map(|h| (h.themes_here)(cwd)).unwrap_or_default();
    if given.is_empty() && wants.len() == 1 && wants[0].name == "theme" && cmd.name != "new" {
        let themes = themes_here(cwd);
        if themes.len() == 1 {
            return vec![Suggestion::new(with_typed(format!("{invocation} {words} {}", themes[0])), format!("do this instead: {} is the theme here", themes[0])), help];
        }
    }
    if !given.is_empty() && wants.first().map(|w| w.name == "theme").unwrap_or(false) && cmd.name != "new" {
        let themes = themes_here(cwd);
        if given.len() == 1 && given[0].chars().any(crate::cli::format::js_ws) {
            let trimmed = given[0].trim_matches(crate::cli::format::js_ws);
            let after_editor = regress::Regex::new(r"^.*?\beditor\s+").ok().and_then(|re| re.find(trimmed).map(|m| trimmed[m.end()..].to_string())).unwrap_or_else(|| trimmed.to_string());
            let rest = match after_editor.strip_prefix(cmd.name.as_str()) {
                Some(r) if r.starts_with(crate::cli::format::js_ws) => r.trim_start_matches(crate::cli::format::js_ws).to_string(),
                _ => after_editor.clone(),
            };
            let mut pasted: Vec<&str> = rest.split(crate::cli::format::js_ws).filter(|w| !w.is_empty()).collect();
            if pasted.is_empty() {
                pasted.push("");
            }
            if themes.iter().any(|t| t == pasted[0]) {
                let quoted: Vec<String> = pasted.iter().map(|w| quote_command_argument(w)).collect();
                return vec![Suggestion::new(with_typed(format!("{invocation} {words} {}", quoted.join(" "))), "do this instead: the command pasted as one word, read as its words"), help];
            }
        }
        if themes.len() == 1 && !given.contains(&themes[0]) {
            let quoted: Vec<String> = given.iter().map(|w| quote_command_argument(w)).collect();
            return vec![Suggestion::new(with_typed(format!("{invocation} {words} {} {}", themes[0], quoted.join(" "))), format!("do this instead: {} is the theme here", themes[0])), help];
        }
    }
    let free = if given.is_empty() && wants.len() == 1 { crate::commands::EDITOR_HOOKS.and_then(|h| (h.free_argument)(cwd, &words)) } else { None };
    if let Some((word, reason)) = free {
        return vec![Suggestion::new(with_typed(format!("{invocation} {words} {word}")), format!("do this instead: {reason}")), help];
    }
    vec![Suggestion::new(format!("{invocation} {words} {}", cmd.usage_str()).trim().to_string(), "usage"), help]
}

