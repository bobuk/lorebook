//! lb: the memory of a project for coding agents (lorebook).

mod agent;
mod cmd;
mod ctx;
mod diagnostics;
mod fail;
mod git_cmd;
mod import_cmd;
mod out;
mod refs_cmd;
mod search_eval;
mod view;

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};

#[derive(Parser)]
#[command(name = "lb", version, about = "lorebook: the memory of a project for coding agents")]
pub struct Cli {
    /// Run as if lb was started in this folder.
    #[arg(short = 'C', global = true, value_name = "PATH")]
    pub dir: Option<PathBuf>,
    /// Machine-readable JSON output.
    #[arg(long, global = true)]
    pub json: bool,
    #[command(subcommand)]
    pub cmd: Cmd,
}

#[derive(Subcommand)]
pub enum Cmd {
    /// Make lorebook.toml and the export folder here; --cm reads a cm project's memory
    /// where cm keeps it (cm writes it, lb refuses writes).
    Init {
        #[arg(long)]
        cm: bool,
    },
    /// Bring existing documents into memory. Alone it shows what AGENTS.md, CLAUDE.md and the
    /// decision records of the project could become, and writes nothing. The documents
    /// themselves are never changed.
    Import {
        /// Print the task for an agent that completes the list of proposals.
        #[arg(long, conflicts_with_all = ["apply", "yes"])]
        prompt: bool,
        /// With --prompt: the area to work on.
        #[arg(long, requires = "prompt")]
        area: Option<String>,
        /// Check a chosen list (the JSON of lb import --json, shortened or edited; `-` reads
        /// stdin) and show what it would write.
        #[arg(long, value_name = "FILE")]
        apply: Option<PathBuf>,
        /// With --apply: write the list, all of it or nothing.
        #[arg(long, requires = "apply")]
        yes: bool,
        /// Import cm's export as it is instead.
        #[arg(long, value_name = "DIR", conflicts_with_all = ["prompt", "area", "apply", "yes"])]
        cm: Option<PathBuf>,
    },
    /// What makes memory need cleaning; --prompt prints the cleaning task for an agent.
    Defrag {
        #[arg(long)]
        prompt: bool,
    },
    /// Set up coding agents, `lb agent install`, and take it back, `lb agent uninstall`.
    Agent {
        #[command(subcommand)]
        cmd: AgentCmd,
    },
    /// The areas; `lb area show KEY`, `lb area add KEY …`, `lb area set KEY …`.
    Area {
        #[command(subcommand)]
        cmd: Option<AreaCmd>,
    },
    /// Add a record. A decision gets its number at once. Exit 8: it is saved, and there is
    /// something to look at (a similar record, a lesson that never applies). Do not repeat it.
    Add(AddArgs),
    /// Change a record on its current version (--base, from lb show). Exit 8: done, with
    /// something to look at, as for add.
    Edit(EditArgs),
    /// Retire a record on its current version: it is no longer active and nothing replaces
    /// it. Its open conflicts close.
    Retire {
        key: String,
        /// The version you read (lb show prints it).
        #[arg(long)]
        base: String,
    },
    /// Link two records that contradict each other, or explain why they are compatible.
    Conflict {
        #[command(subcommand)]
        cmd: ConflictCmd,
    },
    /// The open conflicts; closed ones too with --all.
    Conflicts {
        #[arg(long)]
        all: bool,
    },
    /// One record: its short part and its chunks; `KEY#N` is one chunk, --full every chunk.
    Show {
        target: String,
        #[arg(long)]
        full: bool,
    },
    /// Search chunks: by word, word form or near spelling, chunks with every word first. A
    /// Russian question finds English records too, with no model and no network.
    Search {
        #[arg(required = true)]
        words: Vec<String>,
        #[arg(long)]
        kind: Option<String>,
        #[arg(long)]
        area: Vec<String>,
        /// Replaced records too, after the active ones.
        #[arg(long)]
        all: bool,
        #[arg(long, default_value_t = 8)]
        limit: usize,
        /// Search other branches' pending versions instead (keys come back as branch:KEY).
        #[arg(long)]
        pending: bool,
    },
    /// Measure search on a bundled invented memory: how often the right record is first and
    /// among the first five, for Russian and English questions. Never opens the memory here.
    SearchEval {
        /// Measure times too, with fresh lb processes (use a release build).
        #[arg(long)]
        timings: bool,
        /// Fail (exit 4) below the committed floors, or over the time budget with --timings.
        #[arg(long)]
        check: bool,
        /// The budget of a first Russian answer; it can only be made stricter.
        #[arg(long, value_name = "MS", default_value_t = lorebook_core::search_eval::FIRST_ANSWER_BUDGET_MS)]
        budget_ms: f64,
        /// The source revision to write into the result.
        #[arg(long)]
        revision: Option<String>,
    },
    /// What to know before work: the mandatory rules of the areas of these files, then the
    /// closest chunks of their specs, of decisions and of what --query finds, inside --budget
    /// tokens. What does not fit is listed with the commands that show it.
    Context {
        paths: Vec<PathBuf>,
        #[arg(long)]
        area: Vec<String>,
        #[arg(long)]
        query: Option<String>,
        /// Tokens of the whole text; 0 is the default. Exit 6 when the mandatory rules need more.
        #[arg(long, default_value_t = lorebook_core::DEFAULT_BUDGET)]
        budget: usize,
        /// At most this many decisions of this memory.
        #[arg(long, default_value_t = lorebook_core::DEFAULT_DECISIONS)]
        decisions: usize,
    },
    /// Serve this memory to an agent as MCP tools on stdin and stdout: context, search, show,
    /// add and edit. The client starts it; it ends with the session and listens nowhere.
    Mcp,
    /// The records, active ones unless --all.
    List {
        #[arg(long)]
        kind: Option<String>,
        #[arg(long)]
        area: Option<String>,
        #[arg(long)]
        all: bool,
    },
    /// Read this memory in the browser: areas, records, search, links and commits. Listens on
    /// 127.0.0.1 only, writes nothing, ends with Ctrl+C. --json prints the address as one
    /// line and opens no browser.
    View,
    /// Check the export: readable, in place, written by lb, links and limits. Exit 4 on
    /// problems; an open conflict is a warning and does not change the exit code. Pairs of
    /// similar records and lessons that never apply: exit 8 when there is no problem.
    Check {
        #[command(flatten)]
        cues: CuesArg,
    },
    /// Load the export into the store when git changed it (every command does this first).
    Sync,
    /// The memory of this branch against main: pending records, conflicts, numbers to move.
    Status,
    /// Move this branch's new records off numbers main has taken, and fix references to them.
    Renumber {
        #[arg(long)]
        dry_run: bool,
    },
    /// The commits that changed a record.
    History {
        key: String,
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Active records whose linked files (their refs, their area's paths) changed, were
    /// renamed or went away after them.
    Stale,
    /// Links between memory and code: what is linked to a file, the files of a decision or
    /// an area, suggested links and their application.
    Refs {
        #[command(subcommand)]
        cmd: RefsCmd,
    },
    /// Records pending on other branches and worktrees.
    Pending,
    /// Take files lb did not write into the memory as they are: new version, canonical form.
    Adopt { files: Vec<String> },
}

#[derive(Subcommand)]
pub enum ConflictCmd {
    /// Link A and B, in any order. A pair that is linked already keeps its link and reason.
    Add {
        a: String,
        b: String,
        /// Why they contradict each other.
        #[arg(long, allow_hyphen_values = true)]
        reason: String,
        #[command(flatten)]
        who: Who,
    },
    /// Close a conflict: both records hold, and --reason says why they are compatible.
    Resolve {
        /// The id of the conflict (lb conflicts, or lb show of either record).
        id: String,
        /// The version of the conflict you read.
        #[arg(long)]
        base: String,
        /// Why the two records are compatible.
        #[arg(long, allow_hyphen_values = true)]
        reason: String,
        #[command(flatten)]
        who: Who,
    },
}

#[derive(Subcommand)]
pub enum AgentCmd {
    /// The lorebook block in AGENTS.md (CLAUDE.md, GEMINI.md), the Claude Code skill, the
    /// hooks and the MCP server each agent can use, and .ignore for the export. Safe to run
    /// again: it brings its own parts up to date and changes nothing else.
    Install {
        /// claude, codex, cursor, gemini; every one but gemini when missing (gemini when
        /// GEMINI.md exists).
        #[arg(long = "agent")]
        agents: Vec<String>,
        /// Show what would change.
        #[arg(long)]
        dry_run: bool,
    },
    /// Take back what install put in. What somebody changed or wrote themselves stays.
    Uninstall {
        /// claude, codex, cursor, gemini: only the parts of these, and AGENTS.md and .ignore
        /// stay. Every agent when missing.
        #[arg(long = "agent")]
        agents: Vec<String>,
        /// Show what would change.
        #[arg(long)]
        dry_run: bool,
    },
    /// Answer one hook event of an agent, given on stdin. The agent runs it, not you: it
    /// prints memory for the agent or nothing, within 200 ms, and never fails.
    Hook {
        /// claude, codex, cursor or gemini.
        client: String,
    },
}

#[derive(Subcommand)]
pub enum RefsCmd {
    /// The decisions, other records and areas linked to a file or a folder, directly or
    /// through an area. Renamed files are followed through commits.
    For {
        path: PathBuf,
        /// Replaced records too.
        #[arg(long)]
        all: bool,
    },
    /// The files of a record (KEY) or an area (area:KEY), and its lost links with the reason.
    Files { target: String },
    /// Files the text names and files the first commit changed, for every active decision
    /// and area or for the given ones. Writes nothing; save it with --json for refs apply.
    Suggest {
        /// KEY or area:KEY.
        targets: Vec<String>,
    },
    /// Add the chosen suggestions of a saved list, all of them or none. Chosen are those with
    /// "selected": true in the list and those named with --select.
    Apply {
        /// The list `lb refs suggest --json` printed; `-` reads stdin.
        #[arg(long)]
        file: PathBuf,
        /// The id of a suggestion to apply (repeat).
        #[arg(long, value_name = "ID")]
        select: Vec<String>,
        /// Check the list and show what would change.
        #[arg(long)]
        dry_run: bool,
        #[command(flatten)]
        who: Who,
    },
}

#[derive(Subcommand)]
pub enum AreaCmd {
    Show {
        key: String,
    },
    Add {
        key: String,
        #[command(flatten)]
        a: AreaArgs,
    },
    Set {
        key: String,
        #[command(flatten)]
        a: AreaArgs,
    },
}

#[derive(Args)]
pub struct AreaArgs {
    #[arg(long)]
    pub title: Option<String>,
    /// What the area is about, in a sentence or two.
    #[arg(long)]
    pub about: Option<String>,
    #[arg(long)]
    pub parent: Option<String>,
    /// A file, folder or mask of the code that belongs to the area, relative to the folder
    /// of lorebook.toml; repeat for the whole list.
    #[arg(long = "path")]
    pub paths: Vec<String>,
    /// Clear the paths.
    #[arg(long, conflicts_with = "paths")]
    pub no_paths: bool,
    #[arg(long)]
    pub position: Option<i64>,
}

#[derive(Args)]
pub struct Text {
    /// The body (it may start with "-", as a list does).
    #[arg(long, allow_hyphen_values = true)]
    pub text: Option<String>,
    /// Read the body from a file; `-` reads stdin.
    #[arg(long)]
    pub file: Option<PathBuf>,
}

#[derive(Args)]
pub struct Who {
    /// Who writes: agent (default), person, or a name.
    #[arg(long, default_value = "agent")]
    pub author: String,
    /// The person wrote or asked for this text word for word.
    #[arg(long)]
    pub human: bool,
}

/// The host's description of the conditions it creates.
#[derive(Args)]
pub struct CuesArg {
    /// Which conditions of lessons occur, as JSON: {"combinations": [{"role": [..],
    /// "failure": [..], "areas": [..], "stacks": [..]}]}. A field that is left out allows every
    /// value; `-` reads stdin.
    #[arg(long, value_name = "FILE")]
    pub cues: Option<PathBuf>,
}

/// A lesson by its fields (--kind lesson): when it applies, what to do, what showed it. Its
/// title, short part and body are made from them.
#[derive(Args)]
pub struct LessonArgs {
    /// An area the lesson applies to; repeat for several, any of them fits.
    #[arg(long = "cue-area", value_name = "AREA")]
    pub areas: Vec<String>,
    /// A stack the lesson applies to; repeat for several, any of them fits.
    #[arg(long = "cue-stack", value_name = "STACK")]
    pub stacks: Vec<String>,
    /// The role the lesson applies to.
    #[arg(long = "cue-role", value_name = "ROLE")]
    pub role: Option<String>,
    /// The kind of failure the lesson applies to.
    #[arg(long = "cue-failure", value_name = "FAILURE")]
    pub failure: Option<String>,
    /// What to do.
    #[arg(long, value_name = "TEXT", allow_hyphen_values = true)]
    pub lesson: Option<String>,
    /// What showed it.
    #[arg(long, value_name = "TEXT", allow_hyphen_values = true)]
    pub evidence: Option<String>,
}

impl LessonArgs {
    /// Whether any of the fields is given.
    pub fn given(&self) -> bool {
        !self.areas.is_empty()
            || !self.stacks.is_empty()
            || self.role.is_some()
            || self.failure.is_some()
            || self.lesson.is_some()
            || self.evidence.is_some()
    }
}

#[derive(Args)]
pub struct AddArgs {
    /// decision (default), spec, logic, map, plan, doc or a kind of lorebook.toml.
    #[arg(long, default_value = "decision")]
    pub kind: String,
    #[arg(long)]
    pub area: Option<String>,
    /// What was decided; only a lesson given by its fields has none.
    #[arg(long, required_unless_present_any = ["areas", "stacks", "role", "failure", "lesson", "evidence"])]
    pub title: Option<String>,
    /// The short part; the first paragraph of the body when missing.
    #[arg(long, default_value = "", allow_hyphen_values = true)]
    pub short: String,
    #[command(flatten)]
    pub text: Text,
    /// For kinds keyed by slug; made from the title when missing.
    #[arg(long)]
    pub slug: Option<String>,
    #[arg(long)]
    pub replaces: Vec<String>,
    #[arg(long)]
    pub why: Vec<String>,
    /// A file, folder or mask of the code the record is about, relative to the folder of
    /// lorebook.toml; repeat for several. `:12` and `#anchor` at the end are kept.
    #[arg(long = "ref")]
    pub refs: Vec<String>,
    #[arg(long)]
    pub adr: bool,
    #[command(flatten)]
    pub lesson: LessonArgs,
    #[command(flatten)]
    pub cues: CuesArg,
    #[command(flatten)]
    pub who: Who,
}

#[derive(Args)]
pub struct EditArgs {
    pub key: String,
    /// The version you read (lb show prints it).
    #[arg(long)]
    pub base: String,
    #[arg(long)]
    pub title: Option<String>,
    #[arg(long)]
    pub short: Option<String>,
    #[command(flatten)]
    pub text: Text,
    #[arg(long)]
    pub area: Option<String>,
    /// The whole new why list (repeat); --no-why clears it.
    #[arg(long)]
    pub why: Vec<String>,
    #[arg(long)]
    pub no_why: bool,
    /// The whole new refs list (repeat); --no-refs clears it.
    #[arg(long = "ref")]
    pub refs: Vec<String>,
    #[arg(long)]
    pub no_refs: bool,
    #[arg(long, conflicts_with = "no_adr")]
    pub adr: bool,
    #[arg(long)]
    pub no_adr: bool,
    /// The fields of a lesson that change; the others stay. An empty value clears a cue field.
    #[command(flatten)]
    pub lesson: LessonArgs,
    #[command(flatten)]
    pub cues: CuesArg,
    #[command(flatten)]
    pub who: Who,
}

fn main() {
    let cli = Cli::parse();
    ctx::set_up_git();
    let json = cli.json;
    if let Err(e) = cmd::run(cli) {
        let code = fail::code(&e);
        if json {
            println!("{}", fail::json(&e));
        } else {
            eprintln!("lb: {e:#}");
        }
        std::process::exit(code);
    }
}
