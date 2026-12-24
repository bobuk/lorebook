//! When two chunks say the same: their texts differ only in markup, whitespace and links to
//! records. Every other word counts, so a condition or an explanation keeps a chunk apart.

use std::iter::Peekable;
use std::str::Chars;

/// The text of a chunk without its bullet mark, paired emphasis and code marks, links to
/// records in brackets, and line breaks. `known` says whether a word is the key of a record:
/// `(utf-8)` has the shape of one and is not.
pub(super) fn essence(text: &str, known: &dyn Fn(&str) -> bool) -> String {
    let text = text.trim();
    let bare = without_marks(without_bullet(text));
    let line = without_key_links(&bare, known)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    // «text (d-0001).» and «text.» are the same.
    let mut out = String::with_capacity(line.len());
    for c in line.chars() {
        if matches!(c, '.' | ',' | ';' | ':' | '!' | '?') && out.ends_with(' ') {
            out.pop();
        }
        out.push(c);
    }
    out
}

fn without_bullet(text: &str) -> &str {
    if let Some(rest) = ["- ", "* ", "+ "].iter().find_map(|b| text.strip_prefix(b)) {
        return rest;
    }
    let rest = text.trim_start_matches(|c: char| c.is_ascii_digit());
    if rest.len() < text.len()
        && let Some(rest) = rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") "))
    {
        return rest;
    }
    text
}

/// Takes out pairs of `*`, `_` and backticks. A lone mark stays: `*.rs` is not `.rs`; so does
/// `~~`, because struck text says the opposite.
fn without_marks(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let run = |at: usize| chars[at..].iter().take_while(|c| **c == chars[at]).count();
    let mut out = String::with_capacity(text.len());
    // Closing marks that were paired: where each begins and how long it is.
    let mut closing: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if !matches!(c, '*' | '_' | '`') {
            out.push(c);
            i += 1;
            continue;
        }
        let n = run(i);
        if closing.contains(&(i, n)) {
            i += n;
            continue;
        }
        let before = i.checked_sub(1).map(|k| chars[k]);
        let opens = chars.get(i + n).is_some_and(|c| !c.is_whitespace())
            && (c == '`' || before.is_none_or(|c| !c.is_alphanumeric()));
        let mut end = None;
        let mut k = i + n;
        while opens && k < chars.len() {
            if chars[k] != c {
                k += 1;
                continue;
            }
            let m = run(k);
            let closes =
                c == '`' || (!chars[k - 1].is_whitespace() && chars.get(k + m).is_none_or(|c| !c.is_alphanumeric()));
            if m == n && closes {
                end = Some(k);
                break;
            }
            k += m;
        }
        match end {
            // What is inside a code span is not markup.
            Some(k) if c == '`' => {
                out.extend(&chars[i + n..k]);
                i = k + n;
            }
            Some(k) => {
                closing.push((k, n));
                i += n;
            }
            None => {
                out.extend(&chars[i..i + n]);
                i += n;
            }
        }
    }
    out
}

/// Takes out `(decision 12)`, `(d-0012, d-0014#2)`, `[main:d-0003]`, `(decision "A title")`:
/// brackets with links to records and nothing else.
fn without_key_links(text: &str, known: &dyn Fn(&str) -> bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(['(', '[']) {
        let close = if rest[at..].starts_with('(') { ')' } else { ']' };
        out.push_str(&rest[..at]);
        let inside = &rest[at + 1..];
        match end_of(inside, close) {
            // `[d-0001](https://…)` is a link to a page: its address is a part of the text.
            Some(end) if only_keys(&inside[..end], known) && !inside[end + 1..].starts_with('(') => {
                rest = &inside[end + 1..];
            }
            _ => {
                out.push_str(&rest[at..at + 1]);
                rest = inside;
            }
        }
    }
    out + rest
}

/// Where a bracket closes; brackets in a quoted title do not count.
fn end_of(inside: &str, close: char) -> Option<usize> {
    let mut quote = None;
    for (i, c) in inside.char_indices() {
        match quote {
            Some(end) if c == end => quote = None,
            Some(_) => {}
            None if c == '"' => quote = Some('"'),
            None if c == '«' => quote = Some('»'),
            None if c == close => return Some(i),
            None => {}
        }
    }
    None
}

fn only_keys(inside: &str, known: &dyn Fn(&str) -> bool) -> bool {
    let mut any = false;
    // After «decision» a number or a title in quotes is a link too.
    let mut named = false;
    let mut chars = inside.chars().peekable();
    while let Some(c) = chars.peek().copied() {
        if c.is_whitespace() || c == ',' || c == ';' {
            chars.next();
            continue;
        }
        if c == '"' || c == '«' {
            if !named || !quoted(&mut chars) {
                return false;
            }
            any = true;
            continue;
        }
        let mut word = String::new();
        while let Some(c) = chars.next_if(|c| !c.is_whitespace() && *c != ',' && *c != ';') {
            word.push(c);
        }
        match word.to_lowercase().as_str() {
            "decision" | "decisions" | "решение" | "решения" => named = true,
            "and" | "и" if any => {}
            w if named && w.chars().all(|c| c.is_ascii_digit()) => any = true,
            _ if is_key(&word, known) => any = true,
            _ => return false,
        }
    }
    any
}

fn quoted(chars: &mut Peekable<Chars>) -> bool {
    let end = if chars.next() == Some('«') { '»' } else { '"' };
    chars.any(|c| c == end)
}

/// The key of a record, also with a chunk after it.
fn is_key(word: &str, known: &dyn Fn(&str) -> bool) -> bool {
    match word.split_once('#') {
        Some((key, n)) => !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) && known(key),
        None => word.contains('-') && known(word),
    }
}

#[cfg(test)]
mod tests {
    fn essence(text: &str) -> String {
        super::essence(text, &|key| ["d-0001", "d-0002", "spec-train"].contains(&key))
    }

    #[test]
    fn markup_spaces_and_links_to_records_do_not_count() {
        for same in [
            "- Work lands only through the train. (decision 1)",
            "* **Work** lands only\n  through `the train`. (d-0001, d-0002#3)",
            "2. _Work_ lands only through the train (decisions 1 and 2).",
            "Work lands only through the train. [spec-train]",
            "Work __lands__ only through the train. (decision \"Land (only) one by one\", decision 4)",
            "Work lands only through the train. (решение 7)",
        ] {
            assert_eq!(essence(same), "Work lands only through the train.", "{same}");
        }
        assert_eq!(essence("- Огни горят. (решение «Огни (все) горят»)"), "Огни горят.");
    }

    #[test]
    fn every_other_word_counts() {
        for (a, b) in [
            ("Read *.rs", "Read .rs"),
            ("Read src/foo*", "Read src/foo"),
            ("snake_case", "snakecase"),
            ("Deploy ~~never~~ daily.", "Deploy never daily."),
            ("Deploy daily. (staging only)", "Deploy daily."),
            ("Deploy daily. (decision 1 for staging)", "Deploy daily."),
            ("Wait 5 minutes.", "Wait 6 minutes."),
            ("Two (2) keys", "Two keys"),
            ("See [d-0001](https://example.org)", "See (https://example.org)"),
            ("Written as text (utf-8)", "Written as text"),
        ] {
            assert_ne!(essence(a), essence(b), "{a} | {b}");
        }
        assert_eq!(essence("`*.rs` and `*.ts`"), "*.rs and *.ts");
    }
}
