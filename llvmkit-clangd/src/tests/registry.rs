use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

const REGISTRY: &str = include_str!("../../UPSTREAM.md");
const COMPILE_FAIL: &str = "src/tests/compile_fail/";
const SOURCE_EXTENSIONS: &[&str] = &[
    ".rs", ".cpp", ".c", ".cl", ".h", ".ll", ".def", ".td", ".inc", ".md",
];

type Target = (String, Option<String>);

fn locator(word: &str) -> bool {
    word.contains('/')
        || word.contains("::")
        || SOURCE_EXTENSIONS
            .iter()
            .any(|extension| word.ends_with(extension))
}

// Same locator shapes as upstream_registry_drift.rs::cites_a_line, with
// Clang's C and OpenCL fixture extensions included.
fn cites_a_line(text: &str) -> bool {
    for (index, _) in text.match_indices(':') {
        if !text[index + 1..].starts_with(|character: char| character.is_ascii_digit()) {
            continue;
        }
        let word = text[..index]
            .rsplit(|character: char| character.is_whitespace() || matches!(character, '`' | '('))
            .next()
            .unwrap();
        if SOURCE_EXTENSIONS
            .iter()
            .any(|extension| word.ends_with(extension))
        {
            return true;
        }
    }
    for (index, spelling) in text.match_indices("line") {
        let after = &text[index + spelling.len()..];
        let after = after.strip_prefix('s').unwrap_or(after);
        if !after.starts_with(' ')
            || !after
                .trim_start()
                .starts_with(|character: char| character.is_ascii_digit())
        {
            continue;
        }
        let before = text[..index].trim_end_matches([' ', ',', ':']);
        if let Some(quoted) = before.strip_suffix('`')
            && let Some((_, name)) = quoted.rsplit_once('`')
            && locator(name)
        {
            return true;
        }
        let word = before
            .split_ascii_whitespace()
            .next_back()
            .unwrap_or_default();
        if locator(word) {
            return true;
        }
    }
    false
}

fn row_targets() -> BTreeSet<Target> {
    let mut targets = BTreeSet::new();
    for row in REGISTRY.lines().filter(|line| line.starts_with("| `")) {
        let (target, columns) = row
            .strip_prefix("| `")
            .unwrap()
            .split_once("` | ")
            .unwrap_or_else(|| panic!("malformed provenance row: {row}"));
        let (source, scope) = columns
            .split_once(" | ")
            .unwrap_or_else(|| panic!("missing source or scope: {row}"));
        assert!(
            !source.trim().trim_matches('`').is_empty(),
            "empty upstream source: {row}"
        );
        assert!(
            !scope.trim_end_matches([' ', '|']).trim().is_empty(),
            "empty scope: {row}"
        );
        assert!(
            !cites_a_line(row),
            "cite a symbol or fixture, not a line: {row}"
        );
        let (path, test) = target
            .split_once("::")
            .map_or((target, None), |(path, test)| (path, Some(test.to_owned())));
        let path = path.replace('\\', "/");
        assert!(
            path.starts_with("src/tests/") && path.ends_with(".rs"),
            "not a crate-local test path: {row}"
        );
        assert!(
            test.is_some() || path.starts_with(COMPILE_FAIL),
            "bare paths are for compile-fail fixtures: {row}"
        );
        assert!(
            targets.insert((path, test)),
            "duplicate provenance row: {row}"
        );
    }
    targets
}

fn scan_tests(root: &Path, directory: &Path, tests: &mut BTreeSet<Target>) {
    for entry in fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            scan_tests(root, &path, tests);
            continue;
        }
        if path.extension().is_none_or(|extension| extension != "rs") {
            continue;
        }
        let relative = path
            .strip_prefix(root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let source = fs::read_to_string(path).unwrap();
        assert!(!source.trim().is_empty(), "empty Rust source: {relative}");
        if relative.starts_with(COMPILE_FAIL) {
            assert!(
                tests.insert((relative.clone(), None)),
                "duplicate fixture: {relative}"
            );
        }
        let lines: Vec<_> = source.lines().map(str::trim).collect();
        for (index, line) in lines.iter().enumerate() {
            if line.starts_with("//") {
                assert!(
                    !cites_a_line(line),
                    "cite a symbol or fixture: {relative}: {line}"
                );
            }
            if *line != "#[test]" {
                continue;
            }
            assert!(
                relative.starts_with("src/tests/") && !relative.starts_with(COMPILE_FAIL),
                "unit test outside its test module: {relative}"
            );
            assert!(
                lines[..index]
                    .iter()
                    .rev()
                    .take_while(|line| line.starts_with('#') || line.starts_with("///"))
                    .any(|line| line.starts_with("///")),
                "test needs a provenance comment: {relative}"
            );
            let name = lines[index + 1..]
                .iter()
                .find(|line| !line.starts_with('#'))
                .and_then(|line| line.split_once("fn "))
                .and_then(|(_, signature)| signature.split_once('('))
                .map(|(name, _)| name)
                .unwrap_or_else(|| panic!("missing function after test attribute: {relative}"));
            assert!(
                tests.insert((relative.clone(), Some(name.to_owned()))),
                "duplicate test name: {relative}::{name}"
            );
        }
    }
}

/// Rust-only D11 provenance guard, adapted from `crates/llvmkit-ir/tests/upstream_registry_drift.rs`
/// (`row_targets`, `workspace_tests`); LLVM's fixture suites do not need a Rust registry.
#[test]
fn registry_matches_test_sources() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut actual = BTreeSet::new();
    scan_tests(root, &root.join("src"), &mut actual);
    let rows = row_targets();
    let missing: Vec<_> = actual.difference(&rows).collect();
    let stale: Vec<_> = rows.difference(&actual).collect();
    assert!(
        missing.is_empty() && stale.is_empty(),
        "missing registry rows: {missing:?}; stale registry rows: {stale:?}"
    );
}
