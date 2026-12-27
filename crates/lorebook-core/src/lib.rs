//! lorebook-core: the memory of a project for coding agents.
//!
//! The [`Store`] (SQLite) is the truth (decision 14). Records are cut into [`Chunk`]s with
//! token counts (decisions 15, 24), so agents read pieces, never whole files. The export
//! is one deterministic text file per record and area (decision 18): it carries the memory
//! through git, and [`Store::sync`] loads it back when git changed it.
//!
//! [`Store::search`], [`Store::search_records`] and [`search_many`] rank in one way. A Russian
//! query finds English records by word lists that come with the library, with no model and no
//! network; [`Query::also`] takes a translation the caller has. [`search_eval`] measures them.
//!
//! [`Store::context_in`] chooses what an agent reads before work inside a strict token budget, or
//! ends with [`Error::Budget`]; what it leaves out is in [`Context::omissions`].
//! [`Store::deliver`] makes the same choice for somebody who did not ask: only what is closely
//! related and what the session does not have yet, as [`Deliveries`] remembers it.
//!
//! A host may note what its agents did with records ([`Store::note_uses`]). The notes stay in the
//! store, never in the export; between equally close records a context prefers the ones that
//! were opened or applied more often ([`Counts::rank`]) and keeps one place for a new record.
//!
//! Two records that contradict each other are linked by a conflict
//! ([`Store::add_conflict`]): one versioned record per pair, open while both sides are
//! active and nobody explained it ([`Store::resolve_conflict`]). [`Store::context`] puts a
//! notice about every open conflict of what it selects inside the same token budget, and
//! [`check`] reports each as a finding of [`Severity::Warning`].
//!
//! [`Store::add_diagnosed`] and its siblings write as [`Store::add`] does and say what to look
//! at: active records that seem to say the same or to contradict each other, and a lesson whose cue the host never
//! creates ([`CueSpace`]). [`Store::audit`] and [`check_diagnosed`] look through a whole memory.
//!
//! Documents a project has already (instruction files of agents, decision records) become
//! proposals ([`preview_import`]); a person chooses from the list, [`check_import`] validates
//! the choice and [`apply_import`] writes all of it or nothing. The sources stay as they are.
//!
//! A [`Reader`] reads this memory together with the ones it includes: areas, lists, search,
//! one record with its links and replacement chain, and its commits. `lb show`, `lb search`
//! and the pages of `lb view` come from it.
//!
//! The library reads no environment and no current folder and never prints: paths, dates
//! and authors come from the caller.

mod branch;
mod chunk;
mod config;
mod conflict;
mod context;
mod date;
mod defrag;
mod diagnostics;
mod document_import;
mod error;
mod export;
mod git;
mod gitdir;
mod head;
mod history;
mod host;
mod import;
mod landed;
mod lessons;
mod lexicon;
mod lock;
mod model;
mod pending;
mod refs;
mod renumber;
mod schema;
mod search;
pub mod search_eval;
mod stems;
mod store;
mod tokens;
mod usage;
mod validate;
mod view;

pub use branch::{Entry, Pending, Status, has_markers, others_pending, status};
pub use chunk::{Chunk, ChunkKind, cut};
pub use config::{
    CM_INIT_TEXT, Config, INIT_TEXT, Include, KindDef, Template, Var, cm_kinds, default_kinds, kind_text, slug,
    with_kind,
};
pub use conflict::{
    CONFLICT, Closure, Conflict, ConflictChange, ConflictSide, ConflictState, ConflictView, NewConflict, Resolution,
    conflicts_in,
};
pub use context::{
    Ask, ConflictNotice, Context, DEFAULT_BUDGET, DEFAULT_DECISIONS, DEFAULT_LESSONS, DeliveredItem, Deliveries,
    Delivery, Fitting, InContext, LeftOut, Occasion, Omission, Piece, Reason, Scope, areas_of, render_notice,
    render_piece,
};
pub use date::{at_of_unix, date_of_unix, is_at, is_date, unix_of_at};
pub use defrag::{Hint, cited_numbers, hints};
pub use diagnostics::{
    Audit, Checked, CueCombination, CueField, CueReport, CueSpace, CueStatus, Diagnostics, FailedCondition,
    SIMILAR_FROM, SimilarPair, SimilarRecord, Written, check_diagnosed,
};
pub use document_import::{
    Candidate, DOCUMENT, Document, DocumentKind, Fragment, FragmentRef, Gone, ImportAction, ImportCue, ImportList,
    ImportOutcome, ImportPlace, ImportPreview, ImportProblem, ImportProposal, ImportStatus, ImportVerb, Memory,
    Previous, Provenance, Resolve, Sources, Target, Unresolved, apply_import, area_text, check_import, document_kind,
    fragments, parse_list, preview_import, proposal_id,
};
pub use error::{Error, Result};
pub use export::{
    File, Finding, Loaded, Severity, adopt, area_path, check, check_in, hash, parse, read_files, record_path,
};
pub use git::{Changes, Checkout, Commit, Git, GitSetup, blob_id, set_up_git};
pub use head::{read_area, read_record, write_area, write_record};
pub use history::{Drift, LinkState, RenameStep, Stale, StaleLink, Step, history, stale};
pub use import::{Imported, break_cycles, cm_files, complete_replaces, import_cm};
pub use lessons::{Cue, LESSON, Lesson, NewLesson, Work, score};
pub use lock::Held;
pub use model::{Area, LinkExpr, Record, State};
pub use pending::{DraftRef, Landing, Proposal, Subject};
pub use refs::{
    Applied, AppliedTo, By, Confidence, Evidence, Limitation, Link, Links, Source, Suggestion, Suggestions, Via,
};
pub use renumber::{Move, number_of_path, renumber, rewrite_keys, rewrite_prose};
pub use search::{Hit, Query, RecordHit, search_many};
pub use stems::{language, stem, stems, stems_in, words};
pub use store::{Backlink, Change, Edit, FileState, Filter, New, Store};
pub use tokens::count;
pub use usage::{Counts, FEW_DELIVERIES, Form, Signal, UsageRun, Use};
pub use validate::{Problem, validate};
pub use view::{
    AreaEntry, ChainLink, Found, Listed, Memories, Page, Past, Reader, Related, Selection, Shown, States, Trail,
    Volume, split_key,
};
