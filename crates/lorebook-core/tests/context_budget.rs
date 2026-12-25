//! The contract of `Store::context`: a strict budget, mandatory rules, one ranking, nothing
//! twice, and everything that is left out said with a command. All records are invented.

use std::collections::BTreeSet;

use lorebook_core::*;

/// The tokens of a text, counted here and not by the library.
fn recount(text: &str) -> usize {
    tiktoken_rs::o200k_base_singleton().encode_ordinary(text).len()
}

fn cfg() -> Config {
    Config::parse("").unwrap()
}

/// A memory with areas `(key, parent, path)`.
fn memory(areas: &[(&str, Option<&str>, &str)]) -> Store {
    let mut s = Store::in_memory(&cfg()).unwrap();
    for (i, (key, parent, path)) in areas.iter().enumerate() {
        s.add_area(Area {
            key: key.to_string(),
            title: key.to_string(),
            position: i as i64 + 1,
            parent: parent.map(Into::into),
            paths: vec![path.to_string()],
            about: String::new(),
        })
        .unwrap();
    }
    s
}

fn put(s: &mut Store, kind: &str, area: &str, title: &str, body: &str, refs: &[&str]) -> String {
    let new = New {
        kind: kind.into(),
        area: Some(area.to_string()).filter(|a| !a.is_empty()),
        title: title.into(),
        body: body.into(),
        refs: refs.iter().map(|r| r.to_string()).collect(),
        author: "agent".into(),
        at: "2026-12-24".into(),
        ..New::default()
    };
    s.add(&cfg(), new).unwrap().record.key
}

fn paths(p: &[&str], query: Option<&str>) -> Ask {
    Ask {
        paths: p.iter().map(|p| p.to_string()).collect(),
        query: query.map(Into::into),
        ..Ask::default()
    }
}

fn shown(c: &Context) -> Vec<String> {
    c.pieces.iter().map(|p| format!("{}#{}", p.key, p.n)).collect()
}

fn left(c: &Context) -> Vec<&str> {
    c.omissions.iter().map(|o| o.address.as_str()).collect()
}

/// What holds for every context: exact tokens within the budget, each address once, every
/// omission with its command, and a text that never hides that something is left out.
fn sound(c: &Context) {
    let text = c.render();
    assert_eq!(c.tokens, recount(&text), "{text}");
    assert!(c.tokens <= c.budget, "{} over {}:\n{text}", c.tokens, c.budget);
    let mut all = shown(c);
    all.extend(c.omissions.iter().map(|o| o.address.clone()));
    all.extend(c.pieces.iter().flat_map(|p| p.same_as.clone()));
    let n = all.len();
    all.sort();
    all.dedup();
    assert_eq!(all.len(), n, "an address is there twice:\n{text}");
    for (i, o) in c.omissions.iter().enumerate() {
        assert_eq!(o.show, format!("lb show {}", o.address));
        assert_eq!(text.contains(&format!("- `{}`", o.show)), i < c.listed, "{text}");
    }
    assert_eq!(text.contains("## Did not fit"), !c.omissions.is_empty(), "{text}");
    let rest = c.omissions.len() - c.listed;
    let more = format!("+{rest} more: `{}`", c.request);
    assert_eq!(text.contains(&more), rest > 0, "{text}");
}

/// The smallest budget an ask can have, as the error of a budget of one token says it.
fn minimum(s: &Store, ask: &Ask, others: &[(&str, &Store)]) -> usize {
    let at = |budget| s.context_with(&Ask { budget, ..ask.clone() }, others);
    let Err(Error::Budget { budget: 1, minimum }) = at(1) else {
        panic!("one token is enough for {ask:?}");
    };
    assert!(at(1).unwrap_err().to_string().contains(&format!("--budget {minimum}")));
    match at(minimum - 1) {
        Err(Error::Budget { minimum: again, .. }) => assert_eq!(again, minimum),
        other => panic!("{:?}", other.map(|c| c.render())),
    }
    let least = at(minimum).unwrap();
    sound(&least);
    minimum
}

/// Two areas, one above the other, with mandatory rules in both and much else.
fn port() -> Store {
    let mut s = memory(&[
        ("port", None, "port/**"),
        ("crane", Some("port"), "port/crane/**"),
        ("fog", None, "fog/**"),
    ]);
    put(
        &mut s,
        "spec",
        "port",
        "port spec",
        "# Port\n\n- Ships are greeted by radio.\n\n## Mandatory rules\n\nHelmets are worn on the quay.\n\n\
         - Nobody swims in the basin.\n\n```sh\n# not a heading\nring-bell\n```\n\n## Tea\n\n- Tea is at four.",
        &[],
    );
    let bullets: String = (0..60)
        .map(|i| format!("- Bolt {i} of the crane is checked on day {i}.\n"))
        .collect();
    let body = format!(
        "## Обязательные правила\n\nКран не поднимает людей.\n\n- Груз не висит над людьми.\n\n# Crane\n\n{bullets}\n\
         ## Counterweight\n\n- The counterweight is never moved in a storm."
    );
    put(&mut s, "spec", "crane", "crane spec", &body, &[]);
    for i in 0..8 {
        let body = format!("Choice {i} about cranes holds.\n\n## Why\n\nReason {i} was written down at length.");
        put(&mut s, "decision", "crane", &format!("Crane choice {i}"), &body, &[]);
    }
    s
}

#[test]
fn every_budget_is_kept_or_refused_with_the_one_that_is_enough() {
    let mut s = port();
    let long = "a heading that goes on and on ".repeat(12);
    put(
        &mut s,
        "spec",
        "fog",
        &format!("fog spec with {long}"),
        &format!(
            "# Fog\n\n- One horn.\n\n## Mandatory rules\n\n- Дуть в горн каждые две минуты.\n\n## {long}\n\n- Two horns.\n- /three horns\n  indented"
        ),
        &[],
    );
    let quote = "it's a \"storm\" & $HOME";
    for ask in [
        paths(&["port/crane/arm.rs"], None),
        paths(&["port/crane/arm.rs"], Some("counterweight in a storm")),
        paths(&["port/crane/arm.rs", "fog/horn.rs"], Some("противовес крана в шторм")),
        paths(&["fog/horn.rs"], Some(quote)),
        paths(&[], Some("crane")),
        paths(&[], Some("кран")),
    ] {
        // Zero and nothing mean the default.
        let default = s.context(&ask).unwrap();
        sound(&default);
        assert_eq!((default.budget, DEFAULT_BUDGET), (4000, 4000));
        let least = minimum(&s, &ask, &[]);
        for budget in (least..least + 60).chain([200, 300, 600, 1500]).filter(|b| *b >= least) {
            sound(&s.context(&Ask { budget, ..ask.clone() }).unwrap());
        }
        // Everything fits its own count exactly.
        let whole = s
            .context(&Ask {
                budget: 100_000,
                ..ask.clone()
            })
            .unwrap();
        sound(&whole);
        assert!(whole.omissions.iter().all(|o| o.cause == LeftOut::Decisions));
        let exact = s
            .context(&Ask {
                budget: whole.tokens,
                ..ask.clone()
            })
            .unwrap();
        assert_eq!(shown(&exact), shown(&whole));
    }
}

#[test]
fn mandatory_rules_of_an_area_and_those_above_are_always_there() {
    let s = port();
    let rules = [
        ("spec-crane", "Кран не поднимает людей."),
        ("spec-crane", "- Груз не висит над людьми."),
        ("spec-port", "Helmets are worn on the quay."),
        ("spec-port", "- Nobody swims in the basin."),
        ("spec-port", "```sh\n# not a heading\nring-bell\n```"),
    ];
    let by_path = paths(&["port/crane/arm.rs"], None);
    let by_area = Ask {
        areas: vec!["crane".into()],
        ..Ask::default()
    };
    for ask in [by_path, by_area.clone()] {
        let least = minimum(&s, &ask, &[]);
        for budget in [least, least + 100, 4000] {
            let c = s.context(&Ask { budget, ..ask.clone() }).unwrap();
            let must: Vec<(&str, &str)> = c
                .pieces
                .iter()
                .filter(|p| p.mandatory)
                .map(|p| (p.key.as_str(), p.text.as_str()))
                .collect();
            assert_eq!(must, rules);
            let text = c.render();
            assert!(text.contains("### Mandatory rules\nHelmets"), "{text}");
            assert!(text.contains("### Обязательные правила\nКран"), "{text}");
        }
        let c = s
            .context(&Ask {
                budget: least,
                ..ask.clone()
            })
            .unwrap();
        assert!(c.pieces.iter().all(|p| p.mandatory), "{}", c.render());
    }
    // The area above an explicit one gives its rules only; the areas stay as asked.
    let c = s.context(&by_area).unwrap();
    assert_eq!(c.areas, ["crane"]);
    assert!(!c.render().contains("Tea is at four") && !left(&c).iter().any(|a| a.starts_with("spec-port")));
    // Another area has no part in it, and words alone choose no area.
    let c = s.context(&paths(&[], Some("bolt"))).unwrap();
    assert!(c.areas.is_empty() && c.pieces.iter().all(|p| !p.mandatory));
}

#[test]
fn a_repeated_area_counts_once() {
    let mut s = port();
    let body = "## Mandatory rules\n\n- The horn is blown every two minutes.\n\n# Fog\n\n- One horn.";
    put(&mut s, "spec", "fog", "fog spec", body, &[]);
    let ask = |areas: &[&str], budget| Ask {
        areas: areas.iter().map(|a| a.to_string()).collect(),
        budget,
        ..Ask::default()
    };
    for (once, repeated) in [
        (&["crane"][..], &["crane", "crane"][..]),
        (&["crane", "fog"], &["crane", "fog", "crane"]),
        (&["fog", "crane"], &["fog", "fog", "crane", "fog"]),
    ] {
        let least = minimum(&s, &ask(once, 0), &[]);
        assert_eq!(minimum(&s, &ask(repeated, 0), &[]), least);
        for budget in [least, least + 100, 600, 4000] {
            let one = s.context(&ask(once, budget)).unwrap();
            let two = s.context(&ask(repeated, budget)).unwrap();
            sound(&one);
            sound(&two);
            assert_eq!(two.areas, once);
            // The pieces, omissions, tokens, request and all the rest.
            let json = |c: &Context| serde_json::to_value(c).unwrap();
            assert_eq!(json(&two), json(&one));
            assert_eq!(two.render(), one.render());
            for a in once {
                assert_eq!(
                    two.request.matches(&format!("--area {a}")).count(),
                    1,
                    "{}",
                    two.request
                );
            }
            for p in &two.pieces {
                assert!(!p.same_as.contains(&format!("{}#{}", p.key, p.n)), "{p:?}");
            }
        }
    }
    let unknown = s.context(&ask(&["crane", "crane", "no-area"], 0));
    assert!(matches!(unknown, Err(Error::NotFound(a)) if a == "no-area"));
}

#[test]
fn a_heading_that_only_resembles_the_convention_is_not_mandatory() {
    let mut s = memory(&[("a", None, "a/**"), ("b", None, "b/**")]);
    put(
        &mut s,
        "spec",
        "a",
        "a spec",
        "## Not mandatory rules\n\n- One.\n\n## Rules\n\n- Two.",
        &[],
    );
    put(
        &mut s,
        "spec",
        "b",
        "b spec",
        "### MANDATORY RULES:\n\n- Three.\n\n#### Details\n\n- Four.",
        &[],
    );
    let c = s.context(&paths(&["a/x", "b/x"], None)).unwrap();
    let must: Vec<&str> = c
        .pieces
        .iter()
        .filter(|p| p.mandatory)
        .map(|p| p.text.as_str())
        .collect();
    assert_eq!(must, ["- Three."], "until the next heading of any level");
}

#[test]
fn the_ranking_takes_the_middle_of_a_spec_and_passes_what_is_too_long() {
    let mut s = memory(&[("yard", None, "yard/**"), ("sea", None, "sea/**")]);
    let bullets: String = (0..80)
        .map(|i| format!("- Fence post {i} is painted green.\n"))
        .collect();
    let long = "The gate opens for one truck at a time and closes behind it. ".repeat(12);
    let body = format!(
        "# Yard\n\n{bullets}\n## Gate\n\n{long}\n\n- The gate code changes on Monday.\n\n## Lamps\n\n{bullets}"
    );
    put(&mut s, "spec", "yard", "yard spec", &body, &[]);
    let direct = put(
        &mut s,
        "decision",
        "",
        "Linked",
        "This one names the file.",
        &["yard/gate.rs"],
    );
    let both = put(
        &mut s,
        "decision",
        "",
        "Gate code",
        "The gate code has six digits.",
        &["yard/gate.rs"],
    );
    let far = put(
        &mut s,
        "decision",
        "sea",
        "Lock gate code",
        "The gate code of the lock is older.",
        &[],
    );
    for i in 0..3 {
        put(
            &mut s,
            "decision",
            "yard",
            &format!("Yard news {i}"),
            &format!("Something {i} happened."),
            &[],
        );
    }
    let ask = |budget| Ask {
        budget,
        ..paths(&["yard/gate.rs"], Some("gate code"))
    };
    let c = s.context(&ask(230)).unwrap();
    sound(&c);
    let text = c.render();
    assert!(
        text.contains("The gate code changes on Monday."),
        "from the middle:\n{text}"
    );
    let decisions: Vec<&str> = c
        .pieces
        .iter()
        .filter(|p| p.kind == "decision")
        .map(|p| p.key.as_str())
        .collect();
    assert!(decisions.starts_with(&[&both, &direct]), "{decisions:?}");
    assert!(
        decisions.contains(&far.as_str()),
        "a strong match elsewhere: {decisions:?}"
    );
    // The long paragraph is close and does not fit; what is after it in the ranking does.
    let gate = c
        .omissions
        .iter()
        .find(|o| o.heading.as_deref() == Some("Gate"))
        .unwrap();
    assert!(gate.tokens > 100 && c.pieces.len() > 3, "{gate:?}\n{text}");
    assert_eq!(c.omissions[0].address, gate.address, "the closest one that is left out");

    // The same memory written in another order, asked twice, gives the same text.
    let mut records = s.records(&Filter::default()).unwrap();
    records.reverse();
    let mut again = Store::in_memory(&cfg()).unwrap();
    again.load(&cfg(), &s.areas().unwrap(), &records).unwrap();
    for budget in [60, 230, 900, 4000] {
        let one = s.context(&ask(budget)).unwrap();
        assert_eq!(one.render(), s.context(&ask(budget)).unwrap().render());
        let two = again.context(&ask(budget)).unwrap();
        assert_eq!((one.render(), one.omissions), (two.render(), two.omissions));
    }
}

#[test]
fn what_a_spec_repeats_is_there_once_and_frees_its_place() {
    let build = |repeated: bool| {
        let mut s = memory(&[("dock", None, "dock/**")]);
        let mut texts = Vec::new();
        for i in 0..5 {
            let text = format!("Dock rule number {i} is kept by the night watch and by the day watch.");
            put(&mut s, "decision", "dock", &format!("Rule {i}"), &text, &[]);
            texts.push(text);
        }
        let bullets: String = texts
            .iter()
            .enumerate()
            .map(|(i, t)| match (repeated, i % 2) {
                (true, 0) => format!(
                    "- **{}** (decision {})\n",
                    t.replace("night watch", "night  watch"),
                    i + 1
                ),
                (true, _) => format!("- {t} (d-{:04}, d-0001#1)\n", i + 1),
                (false, _) => format!("- {t} It holds in winter only. (decision {})\n", i + 1),
            })
            .collect();
        let more: String = (0..30).map(|i| format!("- Rope {i} is dry.\n")).collect();
        put(
            &mut s,
            "spec",
            "dock",
            "dock spec",
            &format!("# Dock\n\n{bullets}{more}"),
            &[],
        );
        s
    };
    let ask = |budget| Ask {
        budget,
        ..paths(&["dock/a.rs"], None)
    };
    let twice = build(true);
    let c = twice.context(&ask(0)).unwrap();
    sound(&c);
    let text = c.render();
    for i in 0..5 {
        assert_eq!(text.matches(&format!("Dock rule number {i} ")).count(), 1, "{text}");
        let p = c.pieces.iter().find(|p| p.key == format!("d-{:04}", i + 1)).unwrap();
        assert_eq!(
            p.same_as,
            [format!("spec-dock#{}", i + 1)],
            "the decision keeps its address"
        );
    }
    assert!(c.omissions.is_empty());
    // The place of the repeated bullets goes to others.
    let ropes = |c: &Context| c.pieces.iter().filter(|p| p.text.contains("Rope")).count();
    let tight = twice.context(&ask(260)).unwrap();
    sound(&tight);
    let other = build(false);
    let apart = other.context(&ask(260)).unwrap();
    sound(&apart);
    assert!(ropes(&tight) > 0 && !left(&tight).iter().any(|a| ["spec-dock#1", "spec-dock#2"].contains(a)));
    // A condition keeps both, whatever the link says.
    let all = other.context(&ask(0)).unwrap();
    assert_eq!(all.render().matches("Dock rule number 3 ").count(), 2);
    assert!(all.pieces.iter().all(|p| p.same_as.is_empty()));
    assert!(shown(&tight).len() > shown(&apart).len());

    // Words alone find both too, outside of any area.
    let c = twice.context(&paths(&[], Some("dock rule number 3"))).unwrap();
    sound(&c);
    assert_eq!(c.render().matches("Dock rule number 3 ").count(), 1, "{}", c.render());

    // Without a place for the decision the spec says it, with the address of the decision.
    let c = twice.context(&Ask { decisions: 1, ..ask(0) }).unwrap();
    sound(&c);
    assert_eq!(c.pieces.iter().filter(|p| p.kind == "decision").count(), 1);
    for i in 0..5 {
        assert_eq!(c.render().matches(&format!("Dock rule number {i} ")).count(), 1);
    }
}

#[test]
fn a_mandatory_text_stays_in_its_section_with_the_address_of_the_decision() {
    let mut s = memory(&[("kiln", None, "kiln/**")]);
    let hot = put(
        &mut s,
        "decision",
        "kiln",
        "Hot kiln",
        "The kiln is never opened hot.",
        &["kiln/door.rs"],
    );
    let cold = put(
        &mut s,
        "decision",
        "kiln",
        "Cold kiln",
        "A cold kiln may be opened.",
        &[],
    );
    let body = format!(
        "# Kiln\n\n- A cold kiln may be opened. ({cold})\n\n## Mandatory rules\n\n- The kiln is *never* opened hot. ({hot})"
    );
    put(&mut s, "spec", "kiln", "kiln spec", &body, &[]);
    let c = s.context(&paths(&["kiln/door.rs"], Some("kiln opened hot"))).unwrap();
    sound(&c);
    let rule = c.pieces.iter().find(|p| p.mandatory).unwrap();
    assert_eq!(
        (rule.key.as_str(), &rule.same_as),
        ("spec-kiln", &vec![format!("{hot}#1")])
    );
    assert!(c.render().contains(&format!("({hot}) [= {hot}#1]")), "{}", c.render());
    assert!(!shown(&c).contains(&format!("{hot}#1")) && shown(&c).contains(&format!("{cold}#1")));

    // The conflicts of a decision come with its text, and a mandatory one needs them.
    let free = minimum(&s, &paths(&["kiln/door.rs"], None), &[]);
    let link = NewConflict {
        a: hot.clone(),
        b: cold.clone(),
        reason: "Open or not.".into(),
        author: "agent".into(),
        at: "2026-12-24".into(),
        ..NewConflict::default()
    };
    s.add_conflict(&cfg(), link).unwrap();
    let ask = paths(&["kiln/door.rs"], None);
    let least = minimum(&s, &ask, &[]);
    assert!(least > free);
    let c = s.context(&Ask { budget: least, ..ask }).unwrap();
    assert!(
        c.conflicts.len() == 1 && c.pieces.iter().any(|p| p.mandatory),
        "{}",
        c.render()
    );
}

#[test]
fn omissions_are_complete_ordered_and_named_from_the_first() {
    let s = port();
    let ask = |budget| Ask {
        budget,
        ..paths(&["port/crane/arm.rs"], Some("counterweight in a storm"))
    };
    let everything = |c: &Context| -> BTreeSet<String> {
        let out = left(c).into_iter().map(String::from);
        shown(c).into_iter().chain(out).collect()
    };
    let whole = s.context(&ask(100_000)).unwrap();
    let mut before: Option<Context> = None;
    for budget in [120, 300, 600, 900, 4000] {
        let c = s.context(&ask(budget)).unwrap();
        sound(&c);
        assert_eq!(everything(&c), everything(&whole), "nothing is lost at {budget}");
        if let Some(b) = &before {
            assert!(c.omissions.len() <= b.omissions.len());
            // What both leave out comes in one order.
            let of = |a: &Context, b: &Context| -> Vec<String> {
                let b = left(b);
                left(a)
                    .into_iter()
                    .filter(|x| b.contains(x))
                    .map(String::from)
                    .collect()
            };
            assert_eq!(of(b, &c), of(&c, b));
        }
        before = Some(c);
    }
    let some = s.context(&ask(300)).unwrap();
    assert!(some.listed < some.omissions.len());
    assert_eq!(
        some.request,
        "lb context port/crane/arm.rs --query 'counterweight in a storm' --budget 300 --json"
    );
}

#[test]
fn the_limit_of_decisions_holds_and_says_what_it_kept_out() {
    let mut s = port();
    for i in 0..4 {
        put(
            &mut s,
            "decision",
            "fog",
            &format!("Horn {i}"),
            &format!("Horn number {i} is loud."),
            &["fog/horn.rs"],
        );
    }
    let decisions = |c: &Context| -> Vec<String> {
        let mut keys: Vec<String> = Vec::new();
        for p in c.pieces.iter().filter(|p| p.kind == "decision") {
            if !keys.contains(&p.key) {
                keys.push(p.key.clone());
            }
        }
        keys
    };
    for (ask, all) in [
        (paths(&["fog/horn.rs"], None), 4),
        (paths(&["fog/horn.rs"], Some("choice about cranes")), 9),
        (paths(&[], Some("horn loud crane choice")), 12),
    ] {
        for limit in [1, 2, 3] {
            let c = s
                .context(&Ask {
                    decisions: limit,
                    ..ask.clone()
                })
                .unwrap();
            sound(&c);
            assert_eq!(decisions(&c).len(), limit, "{all}\n{}", c.render());
            assert!(c.omissions.iter().any(|o| o.cause == LeftOut::Decisions));
            assert!(c.request.contains(&format!("--decisions {limit}")));
        }
        assert!(decisions(&s.context(&ask).unwrap()).len() <= 5, "five by default");
    }
    // The newest of the linked ones first.
    let c = s
        .context(&Ask {
            decisions: 2,
            ..paths(&["fog/horn.rs"], None)
        })
        .unwrap();
    assert_eq!(decisions(&c), ["d-0012", "d-0011"]);
}

#[test]
fn included_memories_keep_their_names_and_their_own_truth() {
    let mut s = port();
    let mut zoo = memory(&[("cage", None, "cage/**")]);
    put(
        &mut zoo,
        "decision",
        "cage",
        "Crane feathers",
        "The crane bird loses feathers in May.",
        &[],
    );
    put(
        &mut zoo,
        "decision",
        "cage",
        "Same words",
        "Choice 1 about cranes holds.",
        &[],
    );
    put(
        &mut zoo,
        "spec",
        "cage",
        "cage spec",
        "## Mandatory rules\n\n- The crane bird loses feathers in May. (decision 1)\n- Feed no crane.",
        &[],
    );
    put(
        &mut s,
        "decision",
        "port",
        "Feathers",
        "Feathers of a crane bird block the drain.",
        &[],
    );
    let others = [("zoo", &zoo)];
    let ask = paths(&["port/crane/arm.rs"], Some("crane bird feathers"));
    let c = s.context_with(&ask, &others).unwrap();
    sound(&c);
    let zoos: Vec<&Piece> = c.pieces.iter().filter(|p| p.key.starts_with("zoo:")).collect();
    assert!(zoos.iter().all(|p| p.reason == Reason::Found && !p.mandatory));
    let bird = zoos.iter().find(|p| p.key == "zoo:d-0001").unwrap();
    assert_eq!(bird.same_as, ["zoo:spec-cage#1"], "one memory repeats itself there too");
    // Equal words of two memories are two facts.
    let c = s
        .context_with(&paths(&[], Some("choice 1 about cranes holds")), &others)
        .unwrap();
    assert!(shown(&c).contains(&"d-0002#1".into()) && shown(&c).contains(&"zoo:d-0002#1".into()));
    // A tight budget leaves some out by their full name.
    let least = minimum(&s, &ask, &others);
    let c = s
        .context_with(
            &Ask {
                budget: least,
                ..ask.clone()
            },
            &others,
        )
        .unwrap();
    assert!(c.omissions.iter().any(|o| o.show == "lb show zoo:d-0001#1"));
    // Without a query they are not asked.
    let c = s.context_with(&paths(&["port/crane/arm.rs"], None), &others).unwrap();
    assert!(!c.render().contains("zoo:") && left(&c).iter().all(|a| !a.contains(':')));
}

#[test]
fn refused_asks_are_refused_as_before() {
    let s = port();
    assert!(matches!(s.context(&paths(&["nowhere.rs"], None)), Err(Error::Rule(m)) if m.contains("give --area")));
    let ask = Ask {
        areas: vec!["no-area".into()],
        budget: 1,
        ..Ask::default()
    };
    assert!(matches!(s.context(&ask), Err(Error::NotFound(a)) if a == "no-area"));
    // A query that finds nothing is an answer, not an error.
    let c = s.context(&paths(&[], Some("zzzzqqqq"))).unwrap();
    assert_eq!(
        (c.pieces.len(), c.omissions.len(), c.render().as_str()),
        (0, 0, "# Memory · areas —\n")
    );
}

#[test]
fn the_request_is_written_for_the_folder_it_runs_in() {
    let s = port();
    let ask = Ask {
        areas: vec!["crane".into()],
        query: Some("-- it's".into()),
        decisions: 2,
        budget: 900,
        ..paths(&["port/crane/my arm.rs", "port/tea.rs", "port/crane", "fog/-x"], None)
    };
    for (folder, seen) in [
        ("", "'port/crane/my arm.rs' port/tea.rs port/crane fog/-x"),
        ("port/crane", "'my arm.rs' ../tea.rs . ../../fog/-x"),
        ("fog", "'../port/crane/my arm.rs' ../port/tea.rs ../port/crane ./-x"),
    ] {
        let c = s.context_from(&ask, &[], None, folder).unwrap();
        sound(&c);
        let options = r"--area crane --query='-- it'\''s' --budget 900 --decisions 2 --json";
        assert_eq!(c.request, format!("lb context {seen} {options}"));
    }
}

#[test]
fn the_kinds_of_an_ask_hold_for_decisions_the_query_finds() {
    let mut s = memory(&[("crane", None, "crane/**")]);
    put(&mut s, "spec", "crane", "crane spec", "- A crane lifts cargo.", &[]);
    let own = put(&mut s, "decision", "crane", "Crane oil", "Oil the crane weekly.", &[]);
    let free = put(
        &mut s,
        "decision",
        "",
        "Crane paint",
        "Paint the crane yellow.",
        &["yard/paint.rs"],
    );
    let ask = |kinds: &[&str]| Ask {
        kinds: kinds.iter().map(|k| k.to_string()).collect(),
        ..paths(&[], Some("crane"))
    };
    let decisions = |ask: &Ask| -> BTreeSet<String> {
        let c = s.context(ask).unwrap();
        sound(&c);
        let of = c.pieces.iter().filter(|p| p.kind == "decision");
        of.map(|p| p.key.clone()).collect()
    };
    let both = BTreeSet::from([own.clone(), free.clone()]);
    assert!(decisions(&ask(&["spec"])).is_empty());
    assert!(
        s.context(&ask(&["spec"]))
            .unwrap()
            .pieces
            .iter()
            .any(|p| p.kind == "spec")
    );
    assert_eq!(decisions(&ask(&["decision"])), both);
    assert_eq!(decisions(&ask(&[])), both);
    // Those of the areas and those that link to the paths come with any kinds.
    let areas = Ask {
        areas: vec!["crane".into()],
        ..ask(&["spec"])
    };
    assert_eq!(decisions(&areas), BTreeSet::from([own]));
    let linked = Ask {
        paths: vec!["yard/paint.rs".into()],
        ..ask(&["spec"])
    };
    assert_eq!(decisions(&linked), BTreeSet::from([free]));
}
