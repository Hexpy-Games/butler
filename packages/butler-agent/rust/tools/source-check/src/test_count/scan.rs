//! Finds the test functions of one source file and their category markers.

use std::collections::BTreeSet;

use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{Attribute, ItemFn, Signature};

use super::CATEGORIES;
use crate::modules::test_function;

const MARKER: &str = "// test-category:";

/// The test functions of one file: how many there are, how many carry no
/// marker, and `(line, problem)` for every malformed or stray marker.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct FileTests {
    pub tests: usize,
    pub unmarked: usize,
    pub problems: Vec<(usize, String)>,
}

/// Scans `source`. A marker belongs to a test when it sits in the comment
/// lines directly above the test or between its attributes and `fn`.
pub(super) fn tests(source: &str) -> Result<FileTests, syn::Error> {
    let file = syn::parse_file(source)?;
    let mut finder = Finder::default();
    finder.visit_file(&file);
    let lines: Vec<&str> = source.lines().collect();
    let mut result = FileTests::default();
    let mut attached = BTreeSet::new();
    for (first, fn_line) in finder.tests {
        result.tests += 1;
        let mut start = first;
        while start > 1 && is_plain_comment(lines.get(start - 2).copied().unwrap_or_default()) {
            start -= 1;
        }
        let marker = (start..=fn_line).find(|line| marker_line(&lines, *line).is_some());
        match marker {
            Some(line) => {
                attached.insert(line);
            }
            None => result.unmarked += 1,
        }
    }
    for number in 1..=lines.len() {
        let Some(category) = marker_line(&lines, number) else {
            continue;
        };
        if !CATEGORIES.contains(&category) {
            result.problems.push((
                number,
                format!(
                    "unknown test category `{category}`; use one of {}",
                    CATEGORIES.join(", ")
                ),
            ));
        } else if !attached.contains(&number) {
            result.problems.push((
                number,
                "test-category marker is not directly above a test function".to_owned(),
            ));
        }
    }
    Ok(result)
}

/// The category named on 1-based `line`, when that line is a marker.
fn marker_line<'a>(lines: &[&'a str], line: usize) -> Option<&'a str> {
    let text = lines.get(line.checked_sub(1)?)?.trim();
    text.strip_prefix(MARKER).map(str::trim)
}

fn is_plain_comment(line: &str) -> bool {
    let line = line.trim_start();
    line.starts_with("//") && !line.starts_with("//!")
}

/// `(first line of the attributes, line of `fn`)` of every test function.
#[derive(Default)]
struct Finder {
    tests: Vec<(usize, usize)>,
}

impl Finder {
    fn record(&mut self, attributes: &[Attribute], signature: &Signature) {
        if !test_function(attributes) {
            return;
        }
        let fn_line = signature.fn_token.span.start().line;
        let first = attributes
            .iter()
            .map(|attribute| attribute.span().start().line)
            .min()
            .unwrap_or(fn_line)
            .min(fn_line);
        self.tests.push((first, fn_line));
    }
}

impl<'ast> Visit<'ast> for Finder {
    fn visit_item_fn(&mut self, item: &'ast ItemFn) {
        self.record(&item.attrs, &item.sig);
        visit::visit_item_fn(self, item);
    }
}

#[cfg(test)]
mod tests {
    use super::{FileTests, tests};
    use crate::wall_clock::raw_budget_assertions;

    /// Pure-logic table: test functions are counted in every module, and a
    /// marker counts only directly above its test with a known category.
    // test-category: pure-logic
    #[test]
    fn counts_test_metadata_and_rejects_unguarded_scenarios() {
        for (body, violations) in [
            ("butler_e2e::gate!(); helper();", 0),
            ("use crate::Helper; butler_e2e::gate!(); helper();", 0),
            ("helper(); butler_e2e::gate!();", 1),
            ("if false { butler_e2e::gate!(); } helper();", 1),
            ("let text = \"butler_e2e::gate!();\"; helper();", 1),
            ("helper();", 1),
        ] {
            let source = format!("#[tokio::test] async fn scenario() {{ {body} }}");
            assert_eq!(crate::e2e_gate::ungated(&source).unwrap().len(), violations);
        }
        crate::model_literals::assert_file_coverage();
        let marked = "// test-category: race\n#[test]\nfn a() {}\n";
        let doc_then_marker = "/// Why.\n// test-category: format-pin\n#[tokio::test(flavor = \"multi_thread\")]\nasync fn a() {}\n";
        let between_attributes = "#[cfg(unix)]\n// test-category: security\n#[test]\nfn a() {}\n";
        let unmarked = "#[test]\nfn a() {}\nmod inner {\n    #[tokio::test]\n    async fn b() {}\n}\nfn helper() {}\n";
        let unknown = "// test-category: slow\n#[test]\nfn a() {}\n";
        let stray = "// test-category: race\n\n#[test]\nfn a() {}\n";
        let not_a_test = "// test-category: race\nfn helper() {}\n";
        let in_string = "#[test]\nfn a() { let _ = \"// test-category: race\"; }\n";
        // (source, tests, unmarked, problem lines)
        for (source, count, without, problems) in [
            (marked, 1, 0, vec![]),
            (doc_then_marker, 1, 0, vec![]),
            (between_attributes, 1, 0, vec![]),
            (unmarked, 2, 2, vec![]),
            (unknown, 1, 0, vec![1]),
            (stray, 1, 1, vec![1]),
            (not_a_test, 0, 0, vec![1]),
            (in_string, 1, 1, vec![]),
        ] {
            let FileTests {
                tests: found,
                unmarked,
                problems: reported,
            } = tests(source).unwrap();
            let lines: Vec<usize> = reported.iter().map(|(line, _)| *line).collect();
            assert_eq!(
                (found, unmarked, lines),
                (count, without, problems),
                "{source}"
            );
        }
        assert!(tests("fn broken( {").is_err());

        // Shipped test hooks: env reads, marker files and test routes count
        // unless test-only or behind a fixture feature.
        for (body, hooks) in [
            ("fn a() { std::env::var(\"BUTLER_E2E_TIER\"); }", 1),
            (
                "fn a() { if matches!(var(\"BUTLER_E2E_X\"), Ok(\"1\")) {} }",
                1,
            ),
            (
                "fn a() { root.join(\"e2e-held\"); route(\"/a/_test/b\"); }",
                2,
            ),
            (
                "#[cfg(debug_assertions)]\nfn a() { var(\"BUTLER_E2E_X\"); }",
                1,
            ),
            ("fn a() { #[cfg(debug_assertions)] hold(\"e2e-held\"); }", 1),
            (
                "#[cfg(feature = \"e2e-fixtures\")]\nfn a() { var(\"BUTLER_E2E_X\"); }",
                0,
            ),
            (
                "fn a() { #[cfg(feature = \"e2e-fixtures\")] hold(\"e2e-held\"); }",
                0,
            ),
            (
                "#[cfg(not(feature = \"e2e-fixtures\"))]\nfn a() { var(\"BUTLER_E2E_X\"); }",
                1,
            ),
            (
                "#[cfg(test)]\nmod t { fn a() { var(\"BUTLER_E2E_X\"); } }",
                0,
            ),
            ("#[test]\nfn a() { var(\"BUTLER_E2E_X\"); }", 0),
            (
                "fn a() { var(\"BUTLER_SHUTDOWN_TRACE\"); code(\"e2e_failed\"); }",
                0,
            ),
            (
                "fn a() { root.join(\"state/e2e-held\"); nest(\"/_test\"); }",
                2,
            ),
            ("fn a() { std::env::var_os(b\"BUTLER_E2E_X\"); }", 1),
            ("fn a() { if cfg!(feature = \"e2e-fixtures\") {} }", 0),
            ("/// Reads `BUTLER_E2E_X`.\nfn a() {}", 0),
            ("impl A { #[test]\nfn a() { var(\"BUTLER_E2E_X\"); } }", 0),
        ] {
            assert_eq!(
                crate::e2e_hooks::hooks(body).unwrap().len(),
                hooks,
                "{body}"
            );
        }
        let counts = |rows: &[(&str, usize)]| -> std::collections::BTreeMap<String, usize> {
            rows.iter()
                .map(|(name, count)| ((*name).to_owned(), *count))
                .collect()
        };
        let baseline = counts(&[("kept", 2), ("grown", 2), ("shrunk", 2)]);
        let found = counts(&[("kept", 2), ("grown", 3), ("shrunk", 1), ("new", 1)]);
        assert_eq!(crate::e2e_hooks::compare(&found, &baseline, true), 2);
        assert_eq!(crate::e2e_hooks::compare(&found, &baseline, false), 3);

        let budget = "#[tokio::test]\nasync fn scenario() { assert!(started.elapsed() < Duration::from_millis(10)); }";
        assert_eq!(
            raw_budget_assertions(budget).unwrap(),
            vec![(2, "scenario".to_owned())]
        );
        let tiered = "#[tokio::test]\nasync fn perf_scenario() { assert!(p95 < Duration::from_millis(10)); }";
        assert_eq!(
            raw_budget_assertions(tiered).unwrap(),
            vec![(2, "perf_scenario".to_owned())]
        );
        for body in [
            "butler_e2e::assert_wall_clock_budget!(started.elapsed(), Duration::from_secs(1), \"budget\");",
            "assert!(started.elapsed() >= Duration::from_secs(5));",
        ] {
            let source = format!("fn helper() {{ {body} }}");
            assert_eq!(
                raw_budget_assertions(&source).unwrap(),
                [] as [(usize, std::string::String); 0]
            );
        }
        for body in [
            "assert!(started.elapsed() <= Duration::from_secs(1));",
            "assert!(Duration::from_secs(1) > started.elapsed());",
            "assert!(measured < Duration::from_secs(1));",
            "assert_eq!(started.elapsed() < limit, true);",
        ] {
            let source = format!("fn helper() {{ {body} }}");
            assert_eq!(raw_budget_assertions(&source).unwrap().len(), 1);
        }
        let elapsed_local = "#[tokio::test]\nasync fn scenario() { let elapsed = started.elapsed(); assert!(elapsed < deadline); }";
        assert_eq!(
            raw_budget_assertions(elapsed_local).unwrap(),
            vec![(2, "scenario".to_owned())]
        );
        let diagnostic_only =
            "#[tokio::test]\nasync fn scenario() { let _elapsed = started.elapsed(); }";
        assert_eq!(
            raw_budget_assertions(diagnostic_only).unwrap(),
            [] as [(usize, std::string::String); 0]
        );
        for (source, lines) in [
            (
                "fn a() -> &'static str { env!(\"CARGO_BIN_EXE_fake\") }",
                vec![1],
            ),
            (
                "fn a() { let _ = option_env!(\"CARGO_BIN_EXE_fake\"); }",
                vec![1],
            ),
            (
                "fn a() { run(format!(\"{}\", std::env!(\"CARGO_BIN_EXE_fake\"))); }",
                vec![1],
            ),
            ("fn a() { env!(\"CARGO_PKG_NAME\"); }", vec![]),
            (
                "/// Not `env!(\"CARGO_BIN_EXE_fake\")`.\nfn a() { fixture_binary(\"CARGO_BIN_EXE_fake\"); }",
                vec![],
            ),
        ] {
            assert_eq!(
                crate::bin_exe::compile_time_binary_paths(source).unwrap(),
                lines,
                "{source}"
            );
        }
    }
}
