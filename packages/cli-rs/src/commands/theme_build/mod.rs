//! `astryx theme build` and `astryx theme palette generate`
//! (`clients/cli/commands/theme.mjs`, `api/theme/build/`,
//! `api/theme/palette/generate/`).

pub mod jsonparse;
pub mod nodepath;
pub mod build_impl;
pub mod coredocs;
pub mod fmt;
pub use build_impl::{check_up_to_date, validate_private_inputs};
pub mod family;
pub mod familybuild;
pub mod fonts;
pub mod icon_imports;
pub mod interception;
pub mod module;
pub mod validate;
pub mod watch;
pub mod palette;
pub mod source;
pub mod css_data;
pub mod csstree;
pub mod setting_effects;
pub mod outputs;
pub mod placement;
pub mod written_values;
pub mod stylesheets;
pub mod typography;
pub mod keypath;
pub mod input_fields;
pub mod self_contained;

use crate::cli::command::{CmdResult, ErrorOpts, Invocation, Out, Suggestion};
use crate::commands::theme::words::{uncaught, words_of, RunMode, ThemeWords};
use crate::discovery::package_manager::{get_cli_invocation, quote_command_argument};
use crate::cli::format::{code, section, text};

/// `theme palette generate <config>`.
pub fn palette_generate(inv: &Invocation, out: &mut Out) -> CmdResult {
    let config = inv.arg(0).unwrap_or_default().to_string();
    let opts = palette::generate::GenerateOptions {
        out: inv.opt_str("out").filter(|s| !s.is_empty()),
        preview: inv.opt_str("preview"),
        overwrite: inv.flag("overwrite"),
    };
    let cwd = inv.cwd.to_string_lossy().into_owned();
    let result = match palette::generate::theme_palette_generate(&config, &opts, &cwd) {
        Ok(r) => r,
        Err(e) => return out.cli_error(&e.message, ErrorOpts::code(e.code)),
    };
    if inv.json() {
        out.json_out("theme.palette.generate", None, result.data, None);
        return Ok(());
    }
    if result.output.is_none() && result.preview.is_none() {
        let subtitle = format!("{} families, {} stops, {}", result.family_count, result.stop_count, result.modes.join(", "));
        let body = palette::generate::serialize_palette_candidate(&result.candidate);
        out.emit(&[section("Palette candidate", Some(&subtitle)), code(body.trim_end())]);
        return Ok(());
    }
    if !result.written {
        out.emit(&[
            text("[skip] One or more requested palette outputs already exist — left as is."),
            text("Pass --overwrite to replace both generated candidate files."),
        ]);
        return Ok(());
    }
    let mut blocks = Vec::new();
    for p in [&result.output, &result.receipt, &result.preview].into_iter().flatten() {
        blocks.push(text(&format!("[ok] Wrote {p}")));
    }
    blocks.push(text("Review and edit the candidate before adopting it as theme-owned palette data."));
    blocks.push(text(&format!(
        "To make or change a theme: the experimental theme editor makes the palettes from one color, {} experimental theme editor set <name> accent <color>.",
        crate::cli::env::cli_invocation(&inv.cwd)
    )));
    out.emit(&blocks);
    Ok(())
}

/// The options `theme build` was given, as Commander hands them over.
pub struct BuildFlags {
    pub out: Option<String>,
    pub watch: bool,
    pub check: bool,
    pub icons_specifier: Option<String>,
    pub family: bool,
    pub family_key: Option<String>,
    /// The words of the group that runs the build.
    pub words: &'static crate::commands::theme::words::ThemeWords,
}

impl BuildFlags {
    pub(crate) fn from(inv: &Invocation) -> BuildFlags {
        BuildFlags {
            words: crate::commands::theme::words::words_of(inv),
            out: inv.opt_str("out").map(String::from),
            watch: inv.flag("watch"),
            check: inv.flag("check"),
            icons_specifier: inv.opt_str("iconsSpecifier").map(String::from),
            family: inv.flag("family"),
            family_key: inv.opt_str("familyKey").map(String::from),
        }
    }
    /// `options.out`, when truthy.
    pub fn out_t(&self) -> Option<&str> {
        self.out.as_deref().filter(|s| !s.is_empty())
    }
    fn icons_t(&self) -> Option<&str> {
        self.icons_specifier.as_deref().filter(|s| !s.is_empty())
    }
    fn key_t(&self) -> Option<&str> {
        self.family_key.as_deref().filter(|s| !s.is_empty())
    }
    /// The mode a suggested build keeps (`BuildMode` from the options).
    pub fn mode(&self) -> source::BuildMode {
        source::BuildMode { check: self.check, out: self.out_t().map(String::from), icons_specifier: self.icons_t().map(String::from) }
    }
    /// The options as a group's checks read them, with `drop` left out.
    fn run_mode(&self, drop: &[&str]) -> RunMode {
        RunMode {
            check: self.check && !drop.contains(&"check"),
            family: self.family && !drop.contains(&"family"),
            icons_specifier: self.icons_specifier.clone(),
            out: if drop.contains(&"out") { None } else { self.out.clone() },
        }
    }
}

/// `themeCommand(words, sub, args, reason)`: a command of this CLI as this
/// project runs it, each argument quoted for the shell.
pub fn theme_command(words: &crate::commands::theme::words::ThemeWords, cwd: &str, sub: &str, args: &[String], reason: &str) -> Suggestion {
    let mut parts = vec![get_cli_invocation(Some(cwd)), words.group.to_string(), sub.to_string()];
    parts.extend(args.iter().map(|a| quote_command_argument(a)));
    Suggestion::new(parts.join(" "), reason)
}

/// A suggested command, with the build it runs when it is one (`buildRun`):
/// the group's checks vet such a build before it is shown.
pub struct Offer {
    pub suggestion: Suggestion,
    pub run: Option<(Vec<String>, RunMode)>,
}

impl From<Suggestion> for Offer {
    fn from(suggestion: Suggestion) -> Self {
        Offer { suggestion, run: None }
    }
}

/// `buildRun(suggestion, files, mode)`.
fn build_run(suggestion: Suggestion, files: Vec<String>, mode: RunMode) -> Offer {
    Offer { suggestion, run: Some((files, mode)) }
}

/// `vet(list)`: every suggested build passes the group's own checks before
/// it is shown; one the group refuses gives way to the refusal's own
/// suggestions. Two guesses that lead to the same line are offered once.
pub fn vet(words: &ThemeWords, cwd: &str, list: Vec<Offer>) -> Result<Vec<Suggestion>, crate::commands::template::ApiError> {
    let mut out: Vec<Suggestion> = Vec::new();
    for offer in list {
        let refused = match (&offer.run, words.preflight) {
            (Some((files, mode)), Some(preflight)) => preflight(files, mode, cwd)?,
            _ => None,
        };
        match refused {
            Some(r) => out.extend(r.suggestions),
            None => out.push(offer.suggestion),
        }
    }
    let mut once: Vec<Suggestion> = Vec::new();
    for s in out {
        if !once.iter().any(|x| x.name == s.name) {
            once.push(s);
        }
    }
    Ok(once)
}

/// `refuseTheme(err, words, fallback)`: an API refusal in the words of the
/// group that ran the build, with `fallback` when it names no command.
pub fn refuse_theme(inv: &Invocation, out: &mut Out, e: build_impl::ApiError, fallback: Vec<Offer>) -> CmdResult {
    let words = words_of(inv);
    let cwd = inv.cwd.to_string_lossy().into_owned();
    let vetted = vet(words, &cwd, e.suggestions.into_iter().map(Offer::from).collect()).and_then(|given| Ok((given, vet(words, &cwd, fallback)?)));
    let (given, fallback) = match vetted {
        Ok(v) => v,
        Err(thrown) => return Err(uncaught(out, &thrown)),
    };
    crate::commands::theme::words::theme_error(inv, out, crate::commands::template::ApiError::with(&e.message, given, e.code), fallback)
}

/// `refuse(message, opts)`: a refusal of the CLI's own, its suggestions vetted.
fn refuse(o: &BuildFlags, cwd: &str, out: &mut Out, message: &str, code: &str, suggestions: Vec<Offer>) -> CmdResult {
    match vet(o.words, cwd, suggestions) {
        Ok(vetted) => out.cli_error(message, ErrorOpts::code(code).suggestions(vetted)),
        Err(thrown) => Err(uncaught(out, &thrown)),
    }
}

/// `buildWithout(drop, reason, only)`: this build again without some of its
/// options.
pub fn build_without(cwd: &str, files: &[String], o: &BuildFlags, drop: &[&str], reason: &str) -> Offer {
    let mut args: Vec<String> = Vec::new();
    if o.family && !drop.contains(&"family") {
        args.push("--family".into());
        args.extend(files.iter().cloned());
        args.push("--family-key".into());
        args.push(o.family_key.clone().unwrap_or_else(|| "undefined".into()));
    } else {
        args.extend(files.iter().cloned());
    }
    if let Some(v) = o.out_t() {
        if !drop.contains(&"out") {
            args.push("--out".into());
            args.push(v.into());
        }
    }
    if o.check && !drop.contains(&"check") {
        args.push("--check".into());
    }
    if o.watch && !drop.contains(&"watch") {
        args.push("--watch".into());
    }
    if let Some(v) = o.icons_t() {
        args.push("--icons-specifier".into());
        args.push(v.into());
    }
    build_run(theme_command(o.words, cwd, o.words.build, &args, reason), files.to_vec(), o.run_mode(drop))
}

/// `globSources(pattern)`: the theme sources a glob matches.
fn glob_sources(pattern: &str, cwd: &str) -> Vec<String> {
    let ext = regress::Regex::new(r"\.(?:[cm]?[jt]sx?)$").expect("regex");
    let stub = regress::Regex::new(r"\.d\.[cm]?ts$").expect("regex");
    source::expand_glob(pattern, cwd)
        .into_iter()
        .filter(|f| {
            ext.find(f).is_some()
                && stub.find(f).is_none()
                && !source::file_head(&nodepath::resolve(cwd, &[f])).contains(source::GENERATED_MARKER)
        })
        .take(8)
        .collect()
}

/// `globSuggestions(pattern, options, words)`.
fn glob_suggestions(pattern: &str, o: &BuildFlags, cwd: &str) -> Vec<Offer> {
    let sources = glob_sources(pattern, cwd);
    let reason = format!(
        "{} {pattern} matches (globs are expanded by your shell, not in quotes)",
        if sources.len() > 1 { "theme sources" } else { "a theme source" }
    );
    let mode = o.mode();
    if o.family {
        if sources.is_empty() {
            return vec![];
        }
        let shape = source::Shape { family: true, family_key: o.key_t().map(String::from), ..Default::default() };
        let run = RunMode { check: o.check, family: true, icons_specifier: o.icons_specifier.clone(), out: None };
        return vec![build_run(Suggestion::new(source::build_suggestion_in(o.words, &sources, &mode, cwd, &shape), reason), sources, run)];
    }
    let run = RunMode { check: o.check, family: false, icons_specifier: o.icons_specifier.clone(), out: o.out.clone() };
    sources
        .iter()
        .map(|s| build_run(Suggestion::new(source::build_suggestion_in(o.words, &[s.clone()], &mode, cwd, &source::Shape::default()), reason.clone()), vec![s.clone()], run.clone()))
        .collect()
}

/// `theme build <files...>` (the build action of `clients/cli/commands/theme.mjs`).
pub fn build(inv: &Invocation, out: &mut Out) -> CmdResult {
    let files = inv.arg_list(0);
    let cwd = inv.cwd.to_string_lossy().into_owned();
    let json = inv.json();
    let o = BuildFlags::from(inv);
    let invalid = "ERR_THEME_INVALID";
    // A group may hold locks while a build or check runs, taken before the
    // build starts; under --watch each rebuild takes them itself.
    if let (Some(hold), false) = (o.words.hold, o.watch) {
        if let Err(thrown) = hold(&files, &cwd, o.check, o.out.as_deref()) {
            return Err(uncaught(out, &thrown));
        }
    }

    for file in &files {
        let file_path = nodepath::resolve(&cwd, &[file]);
        if std::fs::metadata(&file_path).is_ok() {
            continue;
        }
        let globby = file.chars().any(|c| matches!(c, '*' | '?' | '[' | ']' | '{' | '}'));
        let guesses = if globby { vec![] } else { source::theme_source_guesses(file, &cwd) };
        // An editor theme's own source, deleted by hand: the group writes it again.
        let rewrite = if globby { None } else { o.words.missing_source.and_then(|f| f(file, &cwd)) };
        let by = if rewrite.is_some() || globby || !guesses.is_empty() { None } else { source::generated_source_command(&file_path) };
        if let Some(by) = by {
            let suggestions = match by.strip_prefix("astryx") {
                Some(rest) if rest.is_empty() || rest.starts_with(char::is_whitespace) => vec![Suggestion::new(
                    format!("{} {}", get_cli_invocation(Some(&cwd)), rest.trim_start()).trim().to_string(),
                    "the command that writes these files",
                )],
                _ => vec![],
            };
            return refuse(
                &o,
                &cwd,
                out,
                &format!("File not found: {file_path}. It is a generated file: the files beside it are written by {by}, so rebuild it with the command that made it."),
                "ERR_FILE_NOT_FOUND",
                suggestions.into_iter().map(Offer::from).collect(),
            );
        }
        let suggestions: Vec<Offer> = if let Some(r) = rewrite {
            vec![r.into()]
        } else if globby {
            glob_suggestions(file, &o, &cwd)
        } else if !guesses.is_empty() {
            guesses
                .iter()
                .map(|g| {
                    build_run(
                        Suggestion::new(source::build_suggestion_in(o.words, &[g.clone()], &o.mode(), &cwd, &source::Shape::default()), "a theme source that exists"),
                        vec![g.clone()],
                        o.run_mode(&[]),
                    )
                })
                .collect()
        } else {
            vec![theme_command(o.words, &cwd, "template", &["theme.template.ts".into()], "start a theme source from the annotated template").into()]
        };
        return refuse(&o, &cwd, out, &format!("File not found: {file_path}"), "ERR_FILE_NOT_FOUND", suggestions);
    }

    let build_fallback = if o.out_t().is_some() {
        vec![build_without(&cwd, &files, &o, &["out"], "write the outputs beside the source")]
    } else {
        vec![theme_command(o.words, &cwd, "template", &["theme.template.ts".into()], "an annotated theme source that builds, to compare with").into()]
    };

    let real = |f: &str| {
        let p = nodepath::resolve(&cwd, &[f]);
        std::fs::canonicalize(&p).map(|r| r.to_string_lossy().into_owned()).unwrap_or(p)
    };
    let keys: Vec<String> = files.iter().map(|f| real(f)).collect();
    for (i, key) in keys.iter().enumerate() {
        if keys[..i].contains(key) {
            let once: Vec<String> = files
                .iter()
                .enumerate()
                .filter(|(j, _)| keys.iter().position(|k| k == &keys[*j]) == Some(*j))
                .map(|(_, f)| f.clone())
                .collect();
            return refuse(
                &o,
                &cwd,
                out,
                &format!("{} is given more than once. Select each theme file once.", files[i]),
                invalid,
                vec![build_without(&cwd, &once, &o, &[], "each file once")],
            );
        }
    }

    if o.family != o.key_t().is_some() {
        let mut args = files.clone();
        if let Some(v) = o.out_t() {
            if files.len() == 1 {
                args.push("--out".into());
                args.push(v.into());
            }
        }
        if let Some(v) = o.icons_t() {
            args.push("--icons-specifier".into());
            args.push(v.into());
        }
        if o.check {
            args.push("--check".into());
        }
        let run = RunMode { check: o.check, family: false, icons_specifier: o.icons_specifier.clone(), out: if files.len() == 1 { o.out.clone() } else { None } };
        return refuse(
            &o,
            &cwd,
            out,
            if o.family { "--family requires --family-key <key>" } else { "--family-key requires --family" },
            invalid,
            vec![build_run(theme_command(o.words, &cwd, o.words.build, &args, "build each theme on its own"), files.clone(), run)],
        );
    }
    if o.family && o.out_t().is_some() {
        return refuse(&o, &cwd, out, "--family cannot be combined with --out", invalid, vec![build_without(&cwd, &files, &o, &["out"], "family outputs go beside the family root")]);
    }
    if o.family && o.watch {
        return refuse(&o, &cwd, out, "--family cannot be combined with --watch", invalid, vec![build_without(&cwd, &files, &o, &["watch"], "build the family once")]);
    }
    if o.check && o.watch {
        return refuse(&o, &cwd, out, "--check cannot be combined with --watch", invalid, vec![build_without(&cwd, &files, &o, &["watch"], "check once")]);
    }
    if o.out_t().is_some() && files.len() > 1 {
        return refuse(
            &o,
            &cwd,
            out,
            &format!(
                "--out takes a single output path and {} theme files were given. Build them without --out (each theme writes <name>.css next to its source), or run one invocation per theme.",
                files.len()
            ),
            invalid,
            vec![build_without(&cwd, &files, &o, &["out"], "each theme writes <name>.css next to its source")],
        );
    }
    if o.watch {
        if json {
            return refuse(&o, &cwd, out, "--watch is not supported with --json", invalid, vec![build_without(&cwd, &files, &o, &["watch"], "build once, with a JSON result")]);
        }
        let opts = watch::WatchOptions {
            out: o.out_t().map(String::from),
            icons_specifier: o.icons_specifier.clone(),
            detail: build_impl::detail_chosen(inv).then(|| inv.globals.detail.clone()),
        };
        watch::run(&cwd, &files, &opts);
        return Ok(());
    }
    let preflight = match o.words.preflight {
        Some(preflight) => preflight(&files, &RunMode { check: o.check, family: o.family, icons_specifier: o.icons_specifier.clone(), out: o.out.clone() }, &cwd),
        None => Ok(None),
    };
    let refused = match preflight {
        Ok(r) => r,
        Err(thrown) => return Err(uncaught(out, &thrown)),
    };
    if let Some(refused) = refused {
        let refused = match o.words.follow {
            Some(follow) => match follow(refused, &cwd) {
                Ok(followed) => followed,
                Err(thrown) => return Err(uncaught(out, &thrown)),
            },
            None => refused,
        };
        return refuse_theme(inv, out, refused, build_fallback);
    }
    if o.family {
        let mut pve = false;
        let result = {
            let mut log = build_impl::Logger { out: &mut *out, silent: json };
            familybuild::theme_build_family(
                &files,
                o.key_t().unwrap_or_default(),
                o.check,
                o.icons_specifier.as_deref(),
                &cwd,
                &inv.cli_root.to_string_lossy(),
                &mut log,
                &mut pve,
                Some(o.words),
            )
        };
        return match result {
            Ok(r) => {
                if json {
                    out.json_out_response(&r);
                }
                if pve || (r["type"] == "theme.build.check" && r["data"]["upToDate"] == false) {
                    out.exit_code = 1;
                }
                Ok(())
            }
            Err(e) => {
                let fallback = vec![build_without(&cwd, &files, &o, &["family"], "build each theme on its own")];
                refuse_theme(inv, out, e, fallback)
            }
        };
    }
    build_impl::run(inv, out, &files, build_fallback)
}
