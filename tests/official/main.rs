//! The JSON Schema organization's own validation test suite
//! (`suite/README.md` says which version), run whole over every release this
//! contract reads: the required tests and the optional ones. A test the
//! contract answers otherwise is in [`APART`] with the reason, and one there
//! that comes to agree fails too, so the list stays true.

use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::Path;
use xmip_core_contract_json_schema::dialect::Dialect;
use xmip_core_contract_json_schema::schema::Schema;

/// Why the numbers below differ.
const NUMBERS: &str = "the estate's JSON parser holds a number past 64 bits, or of more than 17 \
                       digits, as a binary fraction";
/// Why the content keywords differ.
const CONTENT: &str = "contentEncoding and contentMediaType are annotations, as every release \
                       since 2019-09 has them";

/// The files and cases answered otherwise on purpose, and why: a file, and
/// how the case's description begins.
const APART: &[(&str, &str, &str)] = &[
    ("optional/bignum.json", "float comparison", NUMBERS),
    (
        "optional/bignum.json",
        "minimum integer comparison",
        NUMBERS,
    ),
    ("optional/bignum.json", "enum comparison", NUMBERS),
    ("optional/bignum.json", "const comparison", NUMBERS),
    ("optional/bignum.json", "uniqueItems comparison", NUMBERS),
    ("optional/content.json", "validation of", CONTENT),
];

/// A release as the suite numbers it.
const fn number(dialect: Dialect) -> u32 {
    match dialect {
        Dialect::Draft4 => 4,
        Dialect::Draft6 => 6,
        Dialect::Draft7 => 7,
        Dialect::Draft2019 => 2019,
        Dialect::Draft2020 => 2020,
    }
}

/// Whether a case with this `compatibility` is one of `release` (the suite's
/// README, "Compatibility matching").
fn applies(compatibility: &str, release: u32) -> bool {
    let mut applies = true;
    for constraint in compatibility.split(',').filter(|part| !part.is_empty()) {
        let digits = constraint.trim_start_matches(['<', '=']);
        // One it cannot read leaves the case in, where it is seen.
        let Ok(version) = digits.parse::<u32>() else {
            return true;
        };
        applies = match constraint.trim_end_matches(digits) {
            "<=" => release <= version,
            "=" => release == version,
            _ => release >= version,
        };
        if release <= version {
            break;
        }
    }
    applies
}

/// `schema` saying which release it is written in, where it says none.
fn written_in(schema: &Value, dialect: Dialect) -> Value {
    let mut schema = schema.clone();
    if let Value::Object(keywords) = &mut schema {
        keywords
            .entry("$schema")
            .or_insert_with(|| json!(dialect.uri()));
    }
    schema
}

/// What one case's tests answered otherwise than the suite, each in words.
fn departures(case: &Value, dialect: Dialect) -> Vec<String> {
    let schema = written_in(&case["schema"], dialect);
    let beside: Vec<(String, Value)> = case["externalSchemas"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(uri, schema)| (uri.clone(), written_in(schema, dialect)))
        .collect();
    let beside: Vec<(&str, &Value)> = beside
        .iter()
        .map(|(uri, schema)| (uri.as_str(), schema))
        .collect();
    let bound = match Schema::beside(&schema, &beside) {
        Ok(bound) => bound,
        Err(refused) => return vec![format!("refused at bind: {refused}")],
    };
    let Some(tests) = case["tests"].as_array() else {
        return vec!["a case without tests".to_string()];
    };
    tests
        .iter()
        .filter_map(|test| {
            let data = &test["data"];
            let issues = bound.check(data, data.to_string().len());
            (test["valid"] != issues.is_empty())
                .then(|| format!("{}: {issues:?}", test["description"]))
        })
        .collect()
}

#[test]
fn every_release_answers_as_the_official_suite_says() {
    let suite = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/official/suite");
    let (mut ran, mut wrong, mut met) = (0_usize, Vec::new(), BTreeSet::new());
    for folder in ["", "optional"] {
        let files = std::fs::read_dir(suite.join(folder)).expect("the suite should be there");
        for file in files {
            let file = file.expect("the suite should be read").path();
            if file.extension().is_none_or(|extension| extension != "json") {
                continue;
            }
            let name = file
                .strip_prefix(&suite)
                .expect("it is in the suite")
                .to_string_lossy()
                .replace('\\', "/");
            let text = std::fs::read(&file).expect("the file should be read");
            let read: Value = serde_json::from_slice(&text).expect("the file should be JSON");
            for case in read["tests"].as_array().expect("a file should have cases") {
                let tags = case["tags"].as_array().map_or(&[][..], Vec::as_slice);
                // `format` asserts here (`src/format.rs`).
                if tags.iter().any(|tag| tag == "format-annotation") {
                    continue;
                }
                let described = case["description"].as_str().unwrap_or_default();
                let compatibility = case["compatibility"].as_str().unwrap_or_default();
                for dialect in Dialect::ALL {
                    if !applies(compatibility, number(dialect)) {
                        continue;
                    }
                    ran += case["tests"].as_array().map_or(0, Vec::len);
                    let departures = departures(case, dialect);
                    let apart = APART
                        .iter()
                        .position(|(at, begins, _)| *at == name && described.starts_with(begins));
                    if departures.is_empty() {
                        continue;
                    }
                    if let Some(apart) = apart {
                        met.insert(apart);
                    } else {
                        let said = departures.join("\n    ");
                        wrong.push(format!("{name} {dialect:?} \"{described}\"\n    {said}"));
                    }
                }
            }
        }
    }
    assert!(ran > 7_000, "only {ran} tests ran");
    assert!(
        wrong.is_empty(),
        "{} cases of {ran} tests:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    let agreed: Vec<_> = (0..APART.len()).filter(|at| !met.contains(at)).collect();
    assert!(agreed.is_empty(), "no longer apart: {agreed:?}");
}
