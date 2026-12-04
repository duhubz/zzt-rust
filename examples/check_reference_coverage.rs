//! Guard for `docs/reference-coverage.md`.
//!
//! The ledger is the completeness companion to `docs/divergences.md`: it must
//! contain a row for every procedure/function in the vendored reference. This
//! test keeps the ledger honest as the reference and the port evolve.
//!
//! It checks more than structure: named test citations must resolve to a real
//! `fn` in the cited module/file, reference line numbers must fall inside the
//! cited routine (including its forward declaration), and named `Port` symbols
//! must exist in the Rust source. Wildcard/module-only citations are listed and
//! counted separately instead of being treated as specific evidence.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

const REFERENCE: &str = "reference/reconstruction-of-zzt/SRC";
const LEDGER: &str = "docs/reference-coverage.md";

#[derive(Debug, Clone)]
struct Row {
    id: String,
    unit: String,
    reference: String,
    port: String,
    tests: String,
    disposition: String,
    review: String,
    notes: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RoutineRange {
    start: usize,
    end: usize,
}

#[derive(Debug, Clone)]
struct Declaration {
    name: String,
    line: usize,
    indent: usize,
}

fn every_reference_routine_has_a_ledger_row() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let routines = extract_reference_routines(&root.join(REFERENCE));
    let ledger = fs::read_to_string(root.join(LEDGER)).expect("read reference coverage ledger");
    let rows = parse_rows(&ledger);

    assert!(
        !routines.is_empty(),
        "reference routine extraction found nothing; check the vendored source"
    );
    assert!(
        !rows.is_empty(),
        "reference coverage ledger has no REF- rows"
    );
    let ref_line_count = ledger
        .lines()
        .filter(|line| line.trim_start().starts_with("| REF-"))
        .count();
    assert_eq!(
        rows.len(),
        ref_line_count,
        "a REF- row is malformed (expected at least 9 pipe-separated cells)"
    );

    let mut ids = BTreeSet::new();
    let mut by_reference = BTreeMap::new();
    for row in &rows {
        assert!(ids.insert(row.id.clone()), "duplicate ledger id {}", row.id);
        assert!(
            matches!(
                row.disposition.as_str(),
                "PORTED" | "EQUIVALENT" | "DIVERGENT" | "PLATFORM" | "OUT-OF-SCOPE"
            ),
            "{} has an invalid disposition: {}",
            row.id,
            row.disposition
        );
        assert!(
            matches!(row.review.as_str(), "AUDITED" | "SEEDED" | "WEAK"),
            "{} has an invalid review value: {}",
            row.id,
            row.review
        );
        if row.disposition == "PORTED" {
            assert!(
                row.port != "-",
                "{} is PORTED but has no port symbol",
                row.id
            );
        }
        if row.disposition == "DIVERGENT" || row.disposition == "PLATFORM" {
            assert!(
                row.notes.contains("DIV-") || row.port.contains("DIV-"),
                "{} is {} but does not cite a DIV row",
                row.id,
                row.disposition
            );
        }
        let reference = parse_reference(&row.reference);
        assert!(
            reference.1.is_some(),
            "{} has a malformed reference cell: {}",
            row.id,
            row.reference
        );
        if let Some(previous) = by_reference.insert((reference.0, row.unit.clone()), row.id.clone())
        {
            panic!(
                "duplicate ledger mapping for {}: {} and {}",
                row.unit, previous, row.id
            );
        }
    }

    let mut missing = Vec::new();
    for (file, routine) in routines.keys() {
        if !by_reference.contains_key(&(file.clone(), routine.clone())) {
            missing.push(format!("{file}:{routine}"));
        }
    }
    assert!(
        missing.is_empty(),
        "reference routines missing from {LEDGER}: {}",
        missing.join(", ")
    );

    let module_map = build_module_map(root);
    let defined = collect_defined_symbols(root, &module_map);
    let symbol_map = build_symbol_map(root);

    let mut reference_failures = Vec::new();
    let mut port_failures = Vec::new();
    let mut test_failures = Vec::new();
    let mut review_failures = Vec::new();
    let mut non_specific = Vec::new();
    let mut distinct_specific = BTreeSet::new();
    let mut specific_count = 0usize;
    let mut non_specific_count = 0usize;
    let mut rows_with_only_non_specific = 0usize;

    for row in &rows {
        let (file, line) = parse_reference(&row.reference);
        let line = line.expect("reference line already validated");
        let base = row
            .unit
            .split(" [")
            .next()
            .unwrap_or(&row.unit)
            .trim()
            .to_string();
        match routines.get(&(file.clone(), base.clone())) {
            Some(ranges) => {
                if !ranges
                    .iter()
                    .any(|range| line >= range.start && line <= range.end)
                {
                    let ranges: Vec<String> = ranges
                        .iter()
                        .map(|range| format!("{}..={}", range.start, range.end))
                        .collect();
                    reference_failures.push(format!(
                        "{}: {file}:{line} is outside {base}'s range ({})",
                        row.id,
                        ranges.join(", ")
                    ));
                }
            }
            None => {
                reference_failures.push(format!("{}: routine {base} not found in {file}", row.id))
            }
        }

        check_port_symbols(
            &row.id,
            &row.port,
            root,
            &module_map,
            &symbol_map,
            &defined,
            &mut port_failures,
        );

        let mut row_specific = 0usize;
        let mut row_non_specific = 0usize;
        for citation in row
            .tests
            .split(';')
            .map(str::trim)
            .filter(|citation| !citation.is_empty() && *citation != "-")
        {
            if is_non_specific(citation) {
                non_specific_count += 1;
                row_non_specific += 1;
                non_specific.push(format!("{}: {citation}", row.id));
            } else {
                specific_count += 1;
                row_specific += 1;
                distinct_specific.insert(citation.to_string());
                if let Err(message) = verify_test_citation(citation, root, &module_map) {
                    test_failures.push(format!("{}: {message}", row.id));
                }
            }
        }
        if row_specific == 0 && row_non_specific > 0 {
            rows_with_only_non_specific += 1;
        }

        let has_div_or_platform = row.notes.contains("DIV-")
            || matches!(row.disposition.as_str(), "OUT-OF-SCOPE" | "PLATFORM");
        match row.review.as_str() {
            "AUDITED" if row_specific == 0 && !has_div_or_platform => {
                review_failures.push(format!(
                    "{} is AUDITED but has only non-specific test citations; add a specific test or mark WEAK",
                    row.id
                ));
            }
            "WEAK" if row_specific > 0 || has_div_or_platform || row_non_specific == 0 => {
                review_failures.push(format!(
                    "{} is WEAK but has specific evidence or no citation; mark AUDITED or SEEDED",
                    row.id
                ));
            }
            _ => {}
        }
    }

    assert!(
        reference_failures.is_empty(),
        "reference line-range failures:\n{}",
        reference_failures.join("\n")
    );
    assert!(
        port_failures.is_empty(),
        "missing Port symbols:\n{}",
        port_failures.join("\n")
    );
    assert!(
        test_failures.is_empty(),
        "missing or misattributed test citations:\n{}",
        test_failures.join("\n")
    );
    assert!(
        review_failures.is_empty(),
        "review-status failures:\n{}",
        review_failures.join("\n")
    );

    let audited = rows.iter().filter(|row| row.review == "AUDITED").count();
    let weak = rows.iter().filter(|row| row.review == "WEAK").count();
    let seeded = rows.len() - audited - weak;
    let tested = rows.iter().filter(|row| row.tests != "-").count();
    println!(
        "reference coverage: {} routines, {} audited, {} weak, {} seeded, {} rows with test citations",
        rows.len(),
        audited,
        weak,
        seeded,
        tested
    );
    println!(
        "test citations: {} specific ({} distinct), {} non-specific (wildcard/module-only)",
        specific_count,
        distinct_specific.len(),
        non_specific_count
    );
    println!(
        "rows with only non-specific citations: {}",
        rows_with_only_non_specific
    );
    for citation in &non_specific {
        println!("  non-specific: {citation}");
    }
}

/// Extracts every `(file, routine)` declaration and its line range(s) from the
/// vendored Pascal sources. A routine can have a forward/interface declaration
/// and a definition, so the map stores every range and the validator accepts a
/// line inside any of them. Forward/interface declarations are single-line
/// ranges; definition ranges are bounded by parsing the routine body's
/// `begin`/`end` nesting rather than the next declaration's indentation.
fn extract_reference_routines(directory: &Path) -> BTreeMap<(String, String), Vec<RoutineRange>> {
    let mut routines = BTreeMap::new();
    let mut entries: Vec<_> = fs::read_dir(directory)
        .expect("read reference SRC directory")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "PAS"))
        .collect();
    entries.sort();

    for path in entries {
        let file = path
            .file_name()
            .and_then(|name| name.to_str())
            .expect("reference file name")
            .to_string();
        let source = fs::read_to_string(&path).expect("read reference source");
        routines.extend(extract_routines_from_source(&file, &source));
    }

    routines
}

/// Removes Pascal string literals and comments so block-keyword counting cannot
/// be confused by `'End'`/`'try'` text or commented-out code.
fn strip_pascal(lines: &[&str]) -> Vec<String> {
    let mut stripped = Vec::with_capacity(lines.len());
    let mut in_brace_comment = false;
    let mut in_paren_comment = false;
    for line in lines {
        let mut out = String::new();
        let mut chars = line.chars().peekable();
        let mut in_string = false;
        while let Some(character) = chars.next() {
            if in_brace_comment {
                if character == '}' {
                    in_brace_comment = false;
                }
                continue;
            }
            if in_paren_comment {
                if character == '*' && chars.peek() == Some(&')') {
                    chars.next();
                    in_paren_comment = false;
                }
                continue;
            }
            if in_string {
                if character == '\'' {
                    if chars.peek() == Some(&'\'') {
                        chars.next();
                    } else {
                        in_string = false;
                    }
                }
                continue;
            }
            match character {
                '{' => in_brace_comment = true,
                '(' if chars.peek() == Some(&'*') => {
                    chars.next();
                    in_paren_comment = true;
                }
                '/' if chars.peek() == Some(&'/') => break,
                '\'' => in_string = true,
                _ => out.push(character),
            }
        }
        stripped.push(out);
    }
    stripped
}

/// Extracts routine ranges from one Pascal source. Kept separate so the range
/// logic can be unit-tested with synthetic sources.
fn extract_routines_from_source(
    file: &str,
    source: &str,
) -> BTreeMap<(String, String), Vec<RoutineRange>> {
    let mut routines = BTreeMap::new();
    let raw_lines: Vec<&str> = source.lines().collect();
    let lines = strip_pascal(&raw_lines);
    let mut declarations = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let trimmed = line.trim_start();
        let rest = if let Some(rest) = trimmed.strip_prefix("procedure ") {
            rest
        } else if let Some(rest) = trimmed.strip_prefix("function ") {
            rest
        } else {
            continue;
        };
        let name: String = rest
            .chars()
            .take_while(|character| character.is_ascii_alphanumeric() || *character == '_')
            .collect();
        if name.is_empty() {
            continue;
        }
        declarations.push(Declaration {
            name,
            line: index + 1,
            indent: line.len() - trimmed.len(),
        });
    }

    for declaration in declarations {
        let end = routine_end(&lines, &declaration);
        routines
            .entry((file.to_string(), declaration.name.clone()))
            .or_insert_with(Vec::new)
            .push(RoutineRange {
                start: declaration.line,
                end,
            });
    }

    routines
}

/// Finds the line that ends a routine. An interface/forward declaration has no
/// body and stays a single-line range. A definition starts at the first `begin`
/// one indent level deeper than its declaration (nested procedure declarations
/// are one level deeper still) and ends when its `begin`/`case`/`record`/`asm`
/// nesting returns to zero.
fn routine_end(lines: &[String], declaration: &Declaration) -> usize {
    let mut body_begin = None;
    for (index, line) in lines.iter().enumerate().skip(declaration.line) {
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();
        if indent == declaration.indent + 1 && starts_with_keyword(trimmed, "begin") {
            body_begin = Some(index);
            break;
        }
        if indent <= declaration.indent && is_declaration_or_section(trimmed) {
            break;
        }
    }

    let Some(body_begin) = body_begin else {
        return declaration.line;
    };

    let mut depth = 0isize;
    for (index, line) in lines.iter().enumerate().skip(body_begin) {
        depth += block_delta(line);
        if depth <= 0 {
            return index + 1;
        }
    }

    lines.len()
}

fn starts_with_keyword(line: &str, keyword: &str) -> bool {
    let mut identifiers = extract_identifiers(line).into_iter();
    identifiers
        .next()
        .is_some_and(|identifier| identifier.eq_ignore_ascii_case(keyword))
}

fn is_declaration_or_section(line: &str) -> bool {
    let trimmed = line.trim_start();
    trimmed.starts_with("procedure ")
        || trimmed.starts_with("function ")
        || trimmed.starts_with("implementation")
        || trimmed.starts_with("interface")
        || trimmed.starts_with("type")
        || trimmed.starts_with("const")
        || trimmed.starts_with("var")
        || trimmed.starts_with("uses")
        || trimmed.starts_with("unit ")
}

/// Counts Pascal block openers and closers on one line. `begin`, `case`,
/// `record`, `asm`, and `try` each need an `end`; nested procedures are counted
/// naturally so the outer routine still ends at its own `end;`.
fn block_delta(line: &str) -> isize {
    let mut delta = 0isize;
    for identifier in extract_identifiers(line) {
        if ["begin", "case", "record", "asm", "try"]
            .iter()
            .any(|keyword| identifier.eq_ignore_ascii_case(keyword))
        {
            delta += 1;
        } else if identifier.eq_ignore_ascii_case("end") {
            delta -= 1;
        }
    }
    delta
}

/// Parses the `| REF-... |` rows from the Markdown ledger.
fn parse_rows(ledger: &str) -> Vec<Row> {
    ledger
        .lines()
        .filter(|line| line.trim_start().starts_with("| REF-"))
        .filter_map(|line| {
            let parts: Vec<&str> = line.split('|').map(str::trim).collect();
            if parts.len() < 9 {
                return None;
            }
            Some(Row {
                id: parts[1].to_string(),
                unit: parts[2].to_string(),
                reference: parts[3].to_string(),
                port: parts[4].to_string(),
                tests: parts[5].to_string(),
                disposition: parts[6].to_string(),
                review: parts[7].to_string(),
                notes: parts[8].to_string(),
            })
        })
        .collect()
}

/// Returns `(file, line)` from a `SRC/FILE.PAS:LINE` reference cell.
fn parse_reference(cell: &str) -> (String, Option<usize>) {
    let cell = cell.strip_prefix("SRC/").unwrap_or(cell);
    match cell.split_once(':') {
        Some((file, line)) => (file.to_string(), line.parse().ok()),
        None => (cell.to_string(), None),
    }
}

/// Builds a `module::path` -> file map for `src/**/*.rs`.
fn build_module_map(root: &Path) -> BTreeMap<String, PathBuf> {
    let mut modules = BTreeMap::new();
    let src = root.join("src");
    for path in collect_rs_files(&src) {
        let relative = path.strip_prefix(&src).expect("src-relative path");
        let components: Vec<String> = relative
            .iter()
            .map(|component| component.to_string_lossy().to_string())
            .collect();
        let file_name = components.last().expect("file name");
        let module_path = if file_name == "lib.rs" {
            String::new()
        } else if file_name == "main.rs" {
            "main".to_string()
        } else {
            let mut parts: Vec<String> = components[..components.len() - 1].to_vec();
            if file_name != "mod.rs" {
                parts.push(
                    file_name
                        .strip_suffix(".rs")
                        .unwrap_or(file_name)
                        .to_string(),
                );
            }
            parts.join("::")
        };
        modules.insert(module_path, path);
    }
    modules
}

fn collect_rs_files(directory: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let Ok(entries) = fs::read_dir(directory) else {
        return files;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            files.extend(collect_rs_files(&path));
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
    files.sort();
    files
}

/// Collects defined/imported Rust identifiers so `Port` cells can be checked.
fn collect_defined_symbols(
    root: &Path,
    module_map: &BTreeMap<String, PathBuf>,
) -> BTreeSet<String> {
    let mut defined = BTreeSet::new();
    for module in module_map.keys() {
        for segment in module.split("::").filter(|segment| !segment.is_empty()) {
            defined.insert(segment.to_string());
        }
    }
    for path in collect_rs_files(&root.join("src")) {
        let source = fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
        collect_source_symbols(&source, &mut defined);
    }
    defined
}

fn collect_source_symbols(source: &str, defined: &mut BTreeSet<String>) {
    for line in source.lines() {
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("use ") {
            let rest = rest.split(';').next().unwrap_or(rest);
            for identifier in extract_identifiers(rest) {
                defined.insert(identifier);
            }
        }
        for keyword in [
            "fn", "struct", "enum", "const", "static", "trait", "type", "mod", "union",
        ] {
            if let Some(identifier) = keyword_identifier(trimmed, keyword) {
                defined.insert(identifier);
            }
        }
        if let Some(rest) = trimmed.strip_prefix("let ") {
            let rest = rest.strip_prefix("mut ").unwrap_or(rest);
            let identifier = leading_identifier(rest);
            if !identifier.is_empty() {
                defined.insert(identifier);
            }
        }
    }

    // Enum variants are not preceded by a keyword, so collect the identifiers
    // inside each `enum ... { ... }` block.
    for identifier in collect_enum_variants(source) {
        defined.insert(identifier);
    }
}

/// Removes Rust line/block comments and double-quoted strings so brace counting
/// cannot be confused by `// enum Fake {` or `let s = "{"`.
fn strip_rust(lines: &[&str]) -> Vec<String> {
    let mut stripped = Vec::with_capacity(lines.len());
    let mut in_block_comment = false;
    for line in lines {
        let mut out = String::new();
        let mut chars = line.chars().peekable();
        let mut in_string = false;
        while let Some(character) = chars.next() {
            if in_block_comment {
                if character == '*' && chars.peek() == Some(&'/') {
                    chars.next();
                    in_block_comment = false;
                }
                continue;
            }
            if in_string {
                if character == '\\' {
                    chars.next();
                } else if character == '"' {
                    in_string = false;
                }
                continue;
            }
            match character {
                '/' if chars.peek() == Some(&'/') => break,
                '/' if chars.peek() == Some(&'*') => {
                    chars.next();
                    in_block_comment = true;
                }
                '"' => in_string = true,
                _ => out.push(character),
            }
        }
        stripped.push(out);
    }
    stripped
}

/// Collects the identifiers inside `enum ... { ... }` blocks. The opening
/// brace is counted once (the previous scanner counted it twice, so a
/// multi-line enum stayed "open" and swallowed later identifiers).
fn collect_enum_variants(source: &str) -> BTreeSet<String> {
    let mut variants = BTreeSet::new();
    let raw_lines: Vec<&str> = source.lines().collect();
    let lines = strip_rust(&raw_lines);
    let mut enum_depth = 0isize;
    let mut in_enum = false;
    for line in &lines {
        if !in_enum {
            if let Some(position) = line.find("enum ")
                && line[position..].contains('{')
            {
                in_enum = true;
                enum_depth = 0;
            } else {
                continue;
            }
        }
        for identifier in extract_identifiers(line) {
            variants.insert(identifier);
        }
        enum_depth += brace_delta(line);
        if enum_depth <= 0 {
            in_enum = false;
        }
    }
    variants
}

fn keyword_identifier(line: &str, keyword: &str) -> Option<String> {
    let needle = format!("{keyword} ");
    let mut search_from = 0;
    while let Some(position) = line[search_from..].find(&needle) {
        let absolute = search_from + position;
        let before_ok = absolute == 0
            || line[..absolute]
                .chars()
                .last()
                .is_some_and(|character| !character.is_alphanumeric() && character != '_');
        if before_ok {
            let identifier = leading_identifier(&line[absolute + needle.len()..]);
            if !identifier.is_empty() {
                return Some(identifier);
            }
        }
        search_from = absolute + needle.len();
    }
    None
}

fn brace_delta(line: &str) -> isize {
    line.chars().fold(0, |depth, character| match character {
        '{' => depth + 1,
        '}' => depth - 1,
        _ => depth,
    })
}

fn extract_identifiers(text: &str) -> Vec<String> {
    let mut identifiers = Vec::new();
    let mut current = String::new();
    for character in text.chars() {
        if character.is_ascii_alphanumeric() || character == '_' {
            current.push(character);
        } else if !current.is_empty() {
            identifiers.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        identifiers.push(current);
    }
    identifiers
}

fn leading_identifier(text: &str) -> String {
    text.trim_start()
        .trim_start_matches(['(', ')', ',', ';'])
        .chars()
        .take_while(|character| character.is_ascii_alphanumeric() || *character == '_')
        .collect()
}

fn is_path_like(text: &str) -> bool {
    text == "-"
        || text.starts_with("src/")
        || text.starts_with("tests/")
        || text.ends_with(".rs")
        || text.contains('/')
}

/// Builds a `PathBuf` -> defined/imported symbols map for `src/**/*.rs`.
fn build_symbol_map(root: &Path) -> BTreeMap<PathBuf, BTreeSet<String>> {
    let mut map = BTreeMap::new();
    for path in collect_rs_files(&root.join("src")) {
        let source = fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
        let mut symbols = BTreeSet::new();
        collect_source_symbols(&source, &mut symbols);
        map.insert(path, symbols);
    }
    map
}

fn check_port_symbols(
    row_id: &str,
    port: &str,
    root: &Path,
    module_map: &BTreeMap<String, PathBuf>,
    symbol_map: &BTreeMap<PathBuf, BTreeSet<String>>,
    defined: &BTreeSet<String>,
    failures: &mut Vec<String>,
) {
    if port.trim() == "-" {
        return;
    }
    for segment in port
        .split(';')
        .map(str::trim)
        .filter(|segment| !segment.is_empty())
    {
        if !segment.contains("::") {
            if is_path_like(segment) {
                continue;
            }
            let token = leading_identifier(segment);
            check_symbol_token(row_id, &token, defined, failures);
            continue;
        }

        let parts: Vec<&str> = segment.split("::").collect();
        let first = parts[0].trim();
        let path_token = leading_path_token(first);
        let scope = if is_file_path_like(&path_token) {
            match resolve_port_file(root, &path_token) {
                Some(file) => Some(file),
                None => {
                    failures.push(format!("{}: invalid Port path `{path_token}`", row_id));
                    continue;
                }
            }
        } else {
            module_map.get(first).cloned()
        };

        match scope {
            Some(file) => {
                let Some(symbols) = symbol_map.get(&file) else {
                    failures.push(format!(
                        "{}: Port file `{}` not found",
                        row_id,
                        file.display()
                    ));
                    continue;
                };
                for part in &parts[1..] {
                    for token in part_tokens(part) {
                        check_symbol_token_in_scope(row_id, &token, symbols, &file, failures);
                    }
                }
            }
            None => {
                // No file/module prefix: keep the existing global check.
                for (index, part) in parts.iter().enumerate() {
                    if index == 0 {
                        if is_path_like(part) {
                            continue;
                        }
                        let token = leading_identifier(part);
                        check_symbol_token(row_id, &token, defined, failures);
                    } else {
                        for token in part_tokens(part) {
                            check_symbol_token(row_id, &token, defined, failures);
                        }
                    }
                }
            }
        }
    }
}

fn is_file_path_like(text: &str) -> bool {
    text.starts_with("src/") || text.starts_with("tests/") || text.ends_with(".rs")
}

fn resolve_port_file(root: &Path, path_token: &str) -> Option<PathBuf> {
    // Keep the ledger path inside the repository: reject absolute paths and
    // parent-directory components before joining.
    if path_token.starts_with('/')
        || path_token.contains(':')
        || path_token
            .split(['/', '\\'])
            .any(|component| component == "..")
    {
        return None;
    }
    if path_token.starts_with("src/") || path_token.starts_with("tests/") {
        Some(root.join(path_token))
    } else if path_token.ends_with(".rs") {
        Some(root.join("tests").join(path_token))
    } else {
        None
    }
}

fn leading_path_token(text: &str) -> String {
    text.trim_start()
        .chars()
        .take_while(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '_' | '/' | '.' | '-')
        })
        .collect()
}

fn part_tokens(part: &str) -> Vec<String> {
    part.split('/')
        .flat_map(|sub| sub.split(".."))
        .map(leading_identifier)
        .filter(|token| !token.is_empty())
        .collect()
}

fn check_symbol_token_in_scope(
    row_id: &str,
    token: &str,
    symbols: &BTreeSet<String>,
    file: &Path,
    failures: &mut Vec<String>,
) {
    if token.is_empty() || is_path_like(token) || is_rust_keyword(token) {
        return;
    }
    if !symbols.contains(token) {
        failures.push(format!(
            "{}: Port symbol `{token}` not found in {}",
            row_id,
            file.display()
        ));
    }
}

fn check_symbol_token(
    row_id: &str,
    token: &str,
    defined: &BTreeSet<String>,
    failures: &mut Vec<String>,
) {
    if token.is_empty() || is_path_like(token) || is_rust_keyword(token) {
        return;
    }
    if !defined.contains(token) {
        failures.push(format!("{}: Port symbol `{token}` not found", row_id));
    }
}

fn is_rust_keyword(token: &str) -> bool {
    matches!(
        token,
        "as" | "async"
            | "await"
            | "break"
            | "const"
            | "continue"
            | "crate"
            | "dyn"
            | "else"
            | "enum"
            | "extern"
            | "false"
            | "fn"
            | "for"
            | "if"
            | "impl"
            | "in"
            | "let"
            | "loop"
            | "match"
            | "mod"
            | "move"
            | "mut"
            | "pub"
            | "ref"
            | "return"
            | "self"
            | "Self"
            | "static"
            | "struct"
            | "super"
            | "trait"
            | "true"
            | "type"
            | "union"
            | "unsafe"
            | "use"
            | "where"
            | "while"
    )
}

/// A citation is non-specific when it is a module wildcard or module-only
/// reference rather than a named `fn`.
fn is_non_specific(citation: &str) -> bool {
    if citation.contains('*') {
        return true;
    }
    let parts: Vec<&str> = citation.split("::").collect();
    if parts.len() < 2 {
        return true;
    }
    let last = parts.last().expect("citation part").trim();
    last.is_empty() || last == "tests" || last.ends_with(".rs")
}

fn verify_test_citation(
    citation: &str,
    root: &Path,
    module_map: &BTreeMap<String, PathBuf>,
) -> Result<(), String> {
    let parts: Vec<&str> = citation.split("::").map(str::trim).collect();
    if parts.len() < 2 {
        return Err(format!("citation has no test name: {citation}"));
    }
    let test_name = parts.last().expect("test name").trim();
    if test_name.is_empty() {
        return Err(format!("citation has an empty test name: {citation}"));
    }
    let first = parts[0].trim();
    let file = if first.starts_with("src/") || first.starts_with("tests/") {
        root.join(first)
    } else if first.ends_with(".rs") {
        root.join("tests").join(first)
    } else {
        // Require the full cited module path (minus the test name). A trailing
        // `tests` segment names the file's inline test module, so it is stripped
        // before resolving; a wrong intermediate segment must not fall back to a
        // parent module.
        let mut module_parts: Vec<&str> = parts[..parts.len() - 1].to_vec();
        if module_parts
            .last()
            .is_some_and(|part| part.trim() == "tests")
        {
            module_parts.pop();
        }
        // `mod.rs` owns its parent module path; a citation may spell it as
        // `tui::mod::tests`, so normalize a trailing `mod` segment.
        if module_parts.last().is_some_and(|part| part.trim() == "mod") {
            module_parts.pop();
        }
        if module_parts.is_empty() {
            return Err(format!("citation has no module path: {citation}"));
        }
        let module_path = module_parts.join("::");
        module_map
            .get(&module_path)
            .cloned()
            .ok_or_else(|| format!("cannot resolve module `{module_path}` for `{citation}`"))?
    };

    if !file.is_file() {
        return Err(format!(
            "file not found for `{citation}`: {}",
            file.display()
        ));
    }
    let source =
        fs::read_to_string(&file).map_err(|error| format!("read {}: {error}", file.display()))?;
    if !contains_test(&source, test_name) {
        return Err(format!(
            "test `{test_name}` not found in {} (cited as `{citation}`)",
            file.display()
        ));
    }
    if !has_test_attribute(&source, test_name) {
        return Err(format!(
            "test `{test_name}` in {} is not annotated #[test] (cited as `{citation}`)",
            file.display()
        ));
    }
    Ok(())
}

fn contains_test(source: &str, name: &str) -> bool {
    source.lines().any(|line| fn_name_matches(line, name))
}

fn has_test_attribute(source: &str, name: &str) -> bool {
    let lines: Vec<&str> = source.lines().collect();
    for (index, line) in lines.iter().enumerate() {
        if !fn_name_matches(line, name) {
            continue;
        }
        if line.contains("#[test]") {
            return true;
        }
        let mut cursor = index;
        while cursor > 0 {
            cursor -= 1;
            let trimmed = lines[cursor].trim_start();
            if is_item_boundary(trimmed) {
                break;
            }
            if trimmed.contains("#[test]") {
                return true;
            }
        }
    }
    false
}

fn is_item_boundary(line: &str) -> bool {
    line.starts_with("fn ")
        || line.starts_with("pub fn ")
        || line.starts_with("async fn ")
        || line.starts_with("pub async fn ")
        || line.starts_with("const ")
        || line.starts_with("static ")
        || line.starts_with("struct ")
        || line.starts_with("enum ")
        || line.starts_with("impl ")
        || line.starts_with("mod ")
        || line.starts_with("type ")
        || line == "}"
}

fn fn_name_matches(line: &str, name: &str) -> bool {
    let needle = format!("fn {name}");
    let mut search_from = 0;
    while let Some(position) = line[search_from..].find(&needle) {
        let absolute = search_from + position;
        let after = line[absolute + needle.len()..].chars().next();
        if after.is_none()
            || after == Some('(')
            || after == Some('<')
            || after.is_some_and(|character| character.is_whitespace())
        {
            return true;
        }
        search_from = absolute + needle.len();
    }
    false
}

fn nested_and_forward_declaration_ranges_are_bounded() {
    let source = "interface\n\tprocedure Forwarded;\nimplementation\nprocedure Outer;\n\tprocedure Nested;\n\t\tbegin\n\t\t\tNestedBody;\n\t\tend;\n\tbegin\n\t\tOuterBody;\n\tend;\n";
    let routines = extract_routines_from_source("TEST.PAS", source);
    let key = |name: &str| ("TEST.PAS".to_string(), name.to_string());

    assert_eq!(
        routines.get(&key("Forwarded")),
        Some(&vec![RoutineRange { start: 2, end: 2 }])
    );
    assert_eq!(
        routines.get(&key("Nested")),
        Some(&vec![RoutineRange { start: 5, end: 8 }])
    );
    assert_eq!(
        routines.get(&key("Outer")),
        Some(&vec![RoutineRange { start: 4, end: 11 }])
    );

    // Deliberately wrong line: line 10 belongs to Outer, not Nested. The old
    // next-declaration heuristic made Nested's range swallow it.
    let nested = &routines[&key("Nested")][0];
    assert!(!(nested.start..=nested.end).contains(&10));
    assert!(
        routines[&key("Outer")]
            .iter()
            .any(|range| (range.start..=range.end).contains(&10))
    );
}

fn multi_line_enum_scanning_does_not_double_count_the_opening_brace() {
    let source = "enum Foo {\n    A,\n    B,\n}\nlet leaked = 1;\n";
    let variants = collect_enum_variants(source);
    assert!(variants.contains("A"));
    assert!(variants.contains("B"));
    assert!(!variants.contains("leaked"));
}

fn pascal_strings_and_comments_do_not_change_routine_ranges() {
    let source = "procedure First;\n\tbegin\n\t\tDisplayMessage(200, 'End this game? ');\n\t\t{ end begin case record }\n\t\t(* try end *)\n\t\tFirstBody;\n\tend;\nprocedure Second;\n\tbegin\n\t\tSecondBody;\n\tend;\n";
    let routines = extract_routines_from_source("TEST.PAS", source);
    let key = |name: &str| ("TEST.PAS".to_string(), name.to_string());
    assert_eq!(
        routines.get(&key("First")),
        Some(&vec![RoutineRange { start: 1, end: 7 }])
    );
    assert_eq!(
        routines.get(&key("Second")),
        Some(&vec![RoutineRange { start: 8, end: 11 }])
    );
    assert!(!(routines[&key("First")][0].start..=routines[&key("First")][0].end).contains(&8));

    // A `try` in a string used to keep the routine open through the next one.
    let source = "procedure First;\n\tbegin\n\t\tDisplayMessage(200, 'your disk may be full -- try');\n\tend;\nprocedure Second;\n\tbegin\n\t\tSecondBody;\n\tend;\n";
    let routines = extract_routines_from_source("TEST.PAS", source);
    assert_eq!(
        routines.get(&key("First")),
        Some(&vec![RoutineRange { start: 1, end: 4 }])
    );
    assert_eq!(
        routines.get(&key("Second")),
        Some(&vec![RoutineRange { start: 5, end: 8 }])
    );
}

fn rust_strings_and_comments_do_not_affect_enum_scanning() {
    let source = "// enum Fake {\n/* enum Hidden { */\nlet text = \"{\";\nenum Real {\n    A,\n    B,\n}\nlet leaked = 1;\n";
    let variants = collect_enum_variants(source);
    assert!(variants.contains("A"));
    assert!(variants.contains("B"));
    assert!(!variants.contains("Fake"));
    assert!(!variants.contains("Hidden"));
    assert!(!variants.contains("leaked"));
}

fn test_attribute_detection_allows_multiline_attributes() {
    let source = "#[test]\n#[should_panic(\n    expected = \"x\"\n)]\nfn foo() {}\n";
    assert!(has_test_attribute(source, "foo"));

    let source = "#[test]\nfn foo() {}\n\nfn bar() {}\n";
    assert!(!has_test_attribute(source, "bar"));
}

fn main() {
    every_reference_routine_has_a_ledger_row();
    nested_and_forward_declaration_ranges_are_bounded();
    multi_line_enum_scanning_does_not_double_count_the_opening_brace();
    pascal_strings_and_comments_do_not_change_routine_ranges();
    rust_strings_and_comments_do_not_affect_enum_scanning();
    test_attribute_detection_allows_multiline_attributes();
    println!("reference coverage guard passed");
}
