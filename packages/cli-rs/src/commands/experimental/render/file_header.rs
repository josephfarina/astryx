//! Port of `foundation/render/file-header.mjs`: the plain-text notes a
//! rendered file carries for whoever opens it next.

use crate::text::shell_arg::shell_arg;
use indexmap::IndexMap;

/// `cliCommand(version)`: the command that runs one version of the CLI.
pub fn cli_command(version: Option<&str>) -> String {
    match version {
        Some(v) if !v.is_empty() => format!("npx @astryxdesign/cli@{v}"),
        _ => "npx @astryxdesign/cli".to_string(),
    }
}

/// `commentSafe(text)`: text that cannot end or nest an HTML comment.
fn comment_safe(text: &str) -> String {
    text.replace("--!>", "- ->").replace("-->", "- ->").replace("<!--", "<!- -")
}

/// The most file names the note at the top lists.
const MAX_LISTED: usize = 24;

/// `FileFacts`.
pub struct FileFacts {
    pub cli: Option<String>,
    pub format: u32,
    pub file: String,
    pub page: String,
    pub restored: String,
    pub files: Vec<String>,
    pub not_carried: Vec<String>,
    pub packages: IndexMap<String, String>,
    pub install: Vec<String>,
    pub title: Option<String>,
}

/// `headerNote(facts)`: the note at the top of a rendered file.
pub fn header_note(facts: &FileFacts) -> String {
    let run = cli_command(facts.cli.as_deref());
    let file = shell_arg(&facts.file);
    let listed = |list: &[String]| {
        let shown = list.iter().take(MAX_LISTED).cloned().collect::<Vec<_>>().join(", ");
        let more = if list.len() > MAX_LISTED { format!(", and {} more", list.len() - MAX_LISTED) } else { String::new() };
        format!("{shown}{more}")
    };
    let versions: Vec<String> = facts.packages.iter().map(|(n, v)| format!("{n} {v}")).collect();
    let core = facts.packages.get("@astryxdesign/core");
    let quotable = facts.title.as_deref().map_or(false, |t| !t.contains('<') && !t.contains('>'));
    let title = if quotable { format!(" --title {}", shell_arg(facts.title.as_deref().unwrap_or(""))) } else { String::new() };
    let cli = facts.cli.clone();
    let restored_top = facts.restored.split('/').next().unwrap_or("").to_string();
    let mut lines: Vec<String> = vec![
        format!(
            "Rendered by Astryx: astryx experimental export, @astryxdesign/cli {}, render format {}.",
            cli.as_deref().unwrap_or("(version unknown)"),
            facts.format
        ),
        "This is one file. The page's own script, at the end of the file, draws the page when it".into(),
        "opens, so its buttons and other controls work. The render adds no network request.".into(),
        if !facts.not_carried.is_empty() {
            "It also carries the source of the page, except the files named under \"Not carried\" below; experimental import gives back the rest.".into()
        } else {
            "It also carries the source of the page, so the page can come back exactly.".into()
        },
        String::new(),
        format!("Page: {}", facts.page),
        format!("Carried files ({}): {}", facts.files.len(), listed(&facts.files)),
    ];
    if !facts.not_carried.is_empty() {
        lines.push(format!("Not carried: {} (experimental import cannot give them back)", listed(&facts.not_carried)));
    }
    if !versions.is_empty() {
        lines.push(format!("Rendered with: {}", versions.join(", ")));
    }
    lines.extend([
        String::new(),
        "To change the page, change its source and render it again. Do not edit this HTML:".into(),
        "the carried source does not get the edits you make here, and the page's script draws over them.".into(),
        "Run these commands in the folder that holds this file:".into(),
        format!("  1. Get the source back. This writes {} and the files it imports", facts.restored),
        format!("     (into {restored_top}-2/ and so on when that folder exists; the output names it):"),
        format!("       {run} experimental import {file}"),
        "  2. Edit the restored files.".into(),
        "  3. Render again. A render replaces a file that a render wrote. Step 1 prints this".into(),
        "     command with the folder it wrote:".into(),
        format!("       {run} experimental export {} --out {file}{title}", shell_arg(&facts.restored)),
    ]);
    if facts.title.is_some() && !quotable {
        lines.push("     The page was rendered with --title; step 1 prints the command with it.".into());
    }
    let latest = cli.as_deref().unwrap_or("latest");
    lines.extend([
        format!("To work offline later, install the CLI for your computer while online ({run} docs global/install-once):"),
        format!("       npm install --global @astryxdesign/cli@{latest}"),
        "     Then, still online, run steps 1 and 3 once as astryx, so it keeps the Core a render needs.".into(),
        "     Offline, run the same commands as astryx: npx cannot fetch the CLI without a network.".into(),
        format!("If you have the project, edit {} there instead, and render it in the same way.", facts.page),
        "Inside a project, the project's own CLI answers these commands. A project CLI older than".into(),
        format!(
            "{} writes the page without this note; to keep the note, update that CLI first:",
            cli.as_deref().unwrap_or("the one that rendered this file")
        ),
        format!("       npm install --save-dev @astryxdesign/cli@{latest}"),
    ]);
    if !facts.install.is_empty() {
        lines.push("Outside a project, the CLI supplies Astryx, React and StyleX. Install the other packages first:".into());
        lines.push(format!("       npm install {}", facts.install.join(" ")));
    }
    if let Some(core) = core {
        lines.push(format!("The source was written for @astryxdesign/core {core}. In a project on a newer Core, update the"));
        lines.push("restored code from inside that project (the CLI hands this to the project's own CLI):".into());
        lines.push(format!("       {} upgrade --from {core} --path {} --apply", cli_command(None), shell_arg(&restored_top)));
    }
    lines.extend([
        "Later CLI versions read this file too.".to_string(),
        "If someone edits this HTML after the render, step 1 still gives back the page as rendered,".into(),
        "and it lists the text that changed, so you can make the same change in the source.".into(),
        "The source is in the JSON script block near the end of this file, before the page's script.".into(),
        "Keep it: without it, step 1 can rebuild only the text and the layout from the markup.".into(),
    ]);
    let body = lines.iter().map(|l| if l.is_empty() { String::new() } else { format!("  {}", comment_safe(l)) }).collect::<Vec<_>>().join("\n");
    let note = format!("<!--\n{body}\n-->");
    let re = regress::Regex::with_flags(r"<(?=\/?script)", "gi").unwrap();
    let mut out = String::with_capacity(note.len());
    let mut last = 0;
    for m in re.find_iter(&note) {
        out.push_str(&note[last..m.start()]);
        out.push_str("&lt;");
        last = m.end();
    }
    out.push_str(&note[last..]);
    out
}

/// `endNote(facts)`: the note after the embedded source.
pub fn end_note(cli: Option<&str>, format: u32, file: &str) -> String {
    format!(
        "<!-- Astryx render: the block above is the source of the page (render format {format}), as JSON; each file is base64 with its SHA-256. Get it back: {} experimental import {} -->",
        comment_safe(&cli_command(cli)),
        comment_safe(&shell_arg(file))
    )
}
