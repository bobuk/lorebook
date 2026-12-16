//! Lessons as cm writes them: plan-cm, part 3.

use lorebook_core::*;

fn cfg() -> Config {
    let mut c = Config::parse("").unwrap();
    c.kinds.extend(cm_kinds());
    c
}

fn store() -> Store {
    let mut s = Store::in_memory(&cfg()).unwrap();
    for key in ["code", "train"] {
        s.add_area(Area {
            key: key.into(),
            title: key.into(),
            position: 0,
            parent: None,
            paths: Vec::new(),
            about: String::new(),
        })
        .unwrap();
    }
    s
}

fn lesson(stacks: &[&str], role: Option<&str>, failure: &str, text: &str, at: &str) -> NewLesson {
    NewLesson {
        cue: Cue {
            stacks: stacks.iter().map(|s| s.to_string()).collect(),
            role: role.map(String::from),
            failure: failure.into(),
            ..Cue::default()
        },
        lesson: text.into(),
        evidence: "run 12, ticket trainlnx#03".into(),
        author: "foreman".into(),
        human: false,
        at: at.into(),
    }
}

#[test]
fn a_lesson_is_written_with_its_cue_and_reads_back() {
    let mut s = store();
    let c = cfg();
    s.set_number_floor(LESSON, 35).unwrap();
    let r = s
        .write_lesson(
            &c,
            &lesson(
                &["rust"],
                None,
                "ticket.red",
                "Run cargo test before landing.",
                "2026-12-16",
            ),
        )
        .unwrap();
    assert_eq!(
        (r.key.as_str(), r.title.as_str()),
        ("lesson-36", "stack: rust; failure: ticket.red")
    );
    assert_eq!(
        r.body,
        "Cue: stack: rust; failure: ticket.red\nLesson: Run cargo test before landing.\nEvidence: run 12, ticket trainlnx#03"
    );
    let file = s
        .export(&c)
        .unwrap()
        .into_iter()
        .find(|f| f.path == "lessons/lesson-36.md")
        .unwrap();
    assert!(
        file.text
            .contains("cue_failure = \"ticket.red\"\ncue_stacks = [\"rust\"]"),
        "{}",
        file.text
    );
    let back = Lesson::of(&read_record(&file.path, &file.text).unwrap());
    assert_eq!(
        (back.cue.stacks.clone(), back.evidence.as_str()),
        (vec!["rust".to_string()], "run 12, ticket trainlnx#03")
    );
}

#[test]
fn a_lesson_needs_a_cue_a_text_and_evidence() {
    let mut s = store();
    let c = cfg();
    let mut l = lesson(&[], None, "", "x", "2026-12-16");
    assert!(matches!(s.write_lesson(&c, &l), Err(Error::Rule(_))));
    l = lesson(&["rust"], None, "", "x", "2026-12-16");
    l.evidence = " ".into();
    assert!(matches!(s.write_lesson(&c, &l), Err(Error::Rule(_))));
    l = lesson(&["rust"], None, "", "x", "2026-12-16");
    l.cue.areas = vec!["nope".into()];
    assert!(matches!(s.write_lesson(&c, &l), Err(Error::NotFound(_))));
}

#[test]
fn fitting_lessons_follow_cms_rule() {
    let mut s = store();
    let c = cfg();
    let a = s
        .write_lesson(&c, &lesson(&["rust"], None, "", "A", "2026-12-01"))
        .unwrap();
    let b = s
        .write_lesson(&c, &lesson(&["rust"], Some("fix"), "", "B", "2026-12-02"))
        .unwrap();
    let d = s
        .write_lesson(&c, &lesson(&["rust"], None, "", "D", "2026-12-03"))
        .unwrap();
    s.write_lesson(&c, &lesson(&["swift"], None, "", "E", "2026-12-04"))
        .unwrap();
    s.write_lesson(&c, &lesson(&["rust"], Some("review"), "", "F", "2026-12-05"))
        .unwrap();
    let work = Work {
        role: Some("fix".into()),
        stacks: vec!["rust".into()],
        ..Work::default()
    };
    let keys: Vec<String> = s
        .fitting_lessons(&work, 0)
        .unwrap()
        .into_iter()
        .map(|l| l.key)
        .collect();
    assert_eq!(
        keys,
        vec![b.key.clone(), d.key.clone(), a.key.clone()],
        "two fields first, then newer"
    );
    s.retire(&d.key, &d.version).unwrap();
    assert_eq!(s.fitting_lessons(&work, 1).unwrap()[0].key, b.key);
    assert!(!s.lessons().unwrap().iter().any(|l| l.key == d.key));
}

#[test]
fn a_lesson_is_rewritten_on_its_version_and_an_old_one_comes_back() {
    let mut s = store();
    let c = cfg();
    let r = s
        .write_lesson(&c, &lesson(&["rust"], None, "", "Old text.", "2026-12-01"))
        .unwrap();
    let new = lesson(&["rust", "swift"], None, "", "New text.", "2026-12-02");
    assert!(matches!(
        s.rewrite_lesson(&c, &r.key, "v-old", &new),
        Err(Error::Stale { .. })
    ));
    let r2 = s.rewrite_lesson(&c, &r.key, &r.version, &new).unwrap();
    assert_eq!(Lesson::of(&r2).cue.stacks, vec!["rust", "swift"]);
    s.retire(&r2.key, &r2.version).unwrap();
    let back = s.bring_back_version(&c, &r.key, &r.version, "2026-12-03").unwrap();
    assert_eq!(
        (back.state, back.short.as_str(), back.seq),
        (State::Active, "Old text.", 3)
    );
}

#[test]
fn a_cm_lesson_file_reads_as_a_lesson() {
    let text = "```toml\nkey = \"lesson-5\"\nkind = \"lesson\"\nversion = \"l-lesson-5-1\"\nstate = \"active\"\nseq = 2\nauthor = \"foreman\"\nhuman = false\nadr = false\ntitle = \"stack: rust; failure: ticket.red\"\ncue_stacks = [\"rust\"]\ncue_failure = \"ticket.red\"\nshort = \"Never merge anyway.\"\nat = 1796396889\n```\n\nCue: stack: rust; failure: ticket.red\nLesson: Never merge anyway.\nEvidence: r55#01 (2026-11-27)\n";
    let l = Lesson::of(&read_record("lessons/lesson-5.md", text).unwrap());
    assert_eq!(
        (l.cue.failure.as_str(), l.lesson.as_str(), l.evidence.as_str()),
        ("ticket.red", "Never merge anyway.", "r55#01 (2026-11-27)")
    );
    let w = Work {
        stacks: vec!["rust".into()],
        failure: Some("ticket.red".into()),
        ..Work::default()
    };
    assert_eq!(score(&l.cue, &w), Some(2));
}
