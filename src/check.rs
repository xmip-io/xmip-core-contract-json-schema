//! Holding an instance to a compiled [`Schema`].
//!
//! An issue's `code` is the keyword that failed and its `path` the JSON
//! Pointer of the instance location (RFC 6901, the empty pointer for the
//! whole document), so an operator reads `/lines/0/qty: minimum`. The
//! pointer is spelled only for an issue raised; an instance that holds costs
//! none.
//!
//! The walk is bounded: at most [`DEPTH`] schemas deep, and at most the
//! schema's size times the instance's bytes plus one steps, each schema a
//! place is held to a step. A schema that holds one place to the same
//! schemas over and over, doubling at each level, stops there rather than
//! running for ever; past either bound the walk ends with one issue coded
//! `bound`, where it stopped.
//!
//! What a value alone answers is in `value`, an object's members in `member`
//! and an array's items in `item`.

mod item;
mod member;
mod value;

use crate::chain::DEPTH;
use crate::schema::{Dynamic, Keywords, Node, Schema};
use contract::ValidationIssue;
use contract::place::Place;
use serde_json::Value;
use std::collections::BTreeSet;

/// How far a check may still go, and the resources it came through.
struct Walk {
    /// The steps it has left.
    left: usize,
    /// How many schemas deep it is.
    depth: usize,
    /// The schema resources it is in, outermost first: the dynamic scope a
    /// `$dynamicRef` looks through.
    scope: Vec<usize>,
}

/// Where a check stopped, and which bound stopped it.
enum Stop {
    /// [`DEPTH`] schemas deep.
    Deep(String),
    /// Out of steps.
    Spent(String),
}

/// What the keywords held to one place looked at in it: what
/// `unevaluatedProperties` and `unevaluatedItems` leave alone. Kept only for
/// a schema that has one of them.
#[derive(Default)]
struct Evaluated<'v> {
    names: BTreeSet<&'v str>,
    every_name: bool,
    /// The items before this one, and those of `items` beside them.
    to: usize,
    items: BTreeSet<usize>,
    every_item: bool,
}

impl Evaluated<'_> {
    fn add(&mut self, mut other: Self) {
        self.names.append(&mut other.names);
        self.items.append(&mut other.items);
        self.every_name |= other.every_name;
        self.every_item |= other.every_item;
        self.to = self.to.max(other.to);
    }
}

/// One place in the instance: the value there, and where it is.
#[derive(Clone, Copy)]
struct Here<'v, 'p> {
    value: &'v Value,
    place: &'p Place<'p>,
}

impl Here<'_, '_> {
    fn issue(&self, code: &'static str, message: impl Into<String>) -> ValidationIssue {
        ValidationIssue::at(code, message, self.place.pointer())
    }
}

type Issues = Vec<ValidationIssue>;

impl Schema {
    /// Every way `instance`, read from `read` bytes, departs from this
    /// schema; past the walk's bound, the issues found so far and one coded
    /// `bound`.
    #[must_use]
    pub fn check(&self, instance: &Value, read: usize) -> Vec<ValidationIssue> {
        let size = self.nodes.len();
        let steps = size.saturating_mul(read.saturating_add(1));
        let mut walk = Walk {
            left: steps,
            depth: 0,
            scope: Vec::new(),
        };
        let mut issues = Vec::new();
        let whole = Here {
            value: instance,
            place: &Place::Root,
        };
        let stopped = match self.below(0, whole, &mut walk, &mut issues) {
            Ok(()) => return issues,
            Err(Stop::Deep(path)) => ValidationIssue::at(
                "bound",
                format!("is held to {DEPTH} schemas at once, the most a check follows"),
                path,
            ),
            Err(Stop::Spent(path)) => ValidationIssue::at(
                "bound",
                format!(
                    "took the {steps} steps a schema of {size} parts may take over {read} \
                     bytes; it holds a place to the same schemas over and over"
                ),
                path,
            ),
        };
        issues.push(stopped);
        issues
    }

    /// Holds a place to node `id` where nobody asks what it evaluated: one
    /// below the place its keywords were held to.
    fn below(
        &self,
        id: usize,
        here: Here<'_, '_>,
        walk: &mut Walk,
        out: &mut Issues,
    ) -> Result<(), Stop> {
        self.node(id, here, walk, &mut Evaluated::default(), out)
    }

    /// Whether the place holds to node `id`, for a composition that only
    /// asks; what it evaluated counts where it does.
    fn holds<'v>(
        &self,
        id: usize,
        here: Here<'v, '_>,
        walk: &mut Walk,
        seen: &mut Evaluated<'v>,
    ) -> Result<bool, Stop> {
        let mut issues = Vec::new();
        let mut evaluated = Evaluated::default();
        self.node(id, here, walk, &mut evaluated, &mut issues)?;
        if issues.is_empty() && self.keeps {
            seen.add(evaluated);
        }
        Ok(issues.is_empty())
    }

    /// Holds a place to node `id`: one step, and one schema deeper while it
    /// lasts.
    fn node<'v>(
        &self,
        id: usize,
        here: Here<'v, '_>,
        walk: &mut Walk,
        seen: &mut Evaluated<'v>,
        out: &mut Issues,
    ) -> Result<(), Stop> {
        if walk.depth == DEPTH {
            return Err(Stop::Deep(here.place.pointer()));
        }
        let Some(left) = walk.left.checked_sub(1) else {
            return Err(Stop::Spent(here.place.pointer()));
        };
        walk.left = left;
        let keywords = match &self.nodes[id] {
            Node::Any => return Ok(()),
            Node::Nothing => {
                out.push(here.issue("false", "nothing is allowed here"));
                return Ok(());
            }
            Node::Keywords(keywords) => keywords,
        };
        walk.depth += 1;
        let enters = walk.scope.last() != Some(&keywords.resource);
        if enters {
            walk.scope.push(keywords.resource);
        }
        let held = self.keywords(keywords, here, walk, seen, out);
        if enters {
            walk.scope.pop();
        }
        walk.depth -= 1;
        held
    }

    /// Holds a place to what one schema says; the keywords asking what the
    /// others evaluated last.
    fn keywords<'v>(
        &self,
        keywords: &Keywords,
        here: Here<'v, '_>,
        walk: &mut Walk,
        above: &mut Evaluated<'v>,
        out: &mut Issues,
    ) -> Result<(), Stop> {
        // What is evaluated here counts for the keywords here alone, and for
        // the schema above once these are done.
        let mut seen = Evaluated::default();
        if let Some(target) = keywords.reference {
            self.node(target, here, walk, &mut seen, out)?;
        }
        if let Some(dynamic) = keywords.dynamic {
            let target = self.target(dynamic, &walk.scope);
            self.node(target, here, walk, &mut seen, out)?;
        }
        value::check(keywords, here, out);
        self.composition(keywords, here, walk, &mut seen, out)?;
        match here.value {
            Value::Object(members) => {
                self.members(&keywords.object, (here, members), walk, &mut seen, out)?;
            }
            Value::Array(items) => {
                self.items(&keywords.array, (here, items), walk, &mut seen, out)?;
            }
            _ => {}
        }
        if self.keeps {
            above.add(seen);
        }
        Ok(())
    }

    /// Where a dynamic reference goes from the resources come through: the
    /// outermost that has its anchor, else what it lands on.
    fn target(&self, dynamic: Dynamic, scope: &[usize]) -> usize {
        dynamic
            .name
            .and_then(|name| {
                scope
                    .iter()
                    .find_map(|&resource| self.dynamic.get(&(resource, name)))
            })
            .copied()
            .unwrap_or(dynamic.landed)
    }

    /// The keywords that hold the same place to other schemas.
    fn composition<'v>(
        &self,
        keywords: &Keywords,
        here: Here<'v, '_>,
        walk: &mut Walk,
        seen: &mut Evaluated<'v>,
        out: &mut Issues,
    ) -> Result<(), Stop> {
        for &branch in &keywords.all_of {
            self.node(branch, here, walk, seen, out)?;
        }
        if !keywords.any_of.is_empty() {
            let mut held = false;
            for &branch in &keywords.any_of {
                held |= self.holds(branch, here, walk, seen)?;
                // One is enough, unless what the others evaluate is asked.
                if held && !self.keeps {
                    break;
                }
            }
            if !held {
                out.push(here.issue("anyOf", "matches none of the alternatives"));
            }
        }
        if !keywords.one_of.is_empty() {
            let mut matching = 0;
            for &branch in &keywords.one_of {
                if self.holds(branch, here, walk, seen)? {
                    matching += 1;
                }
            }
            if matching != 1 {
                let message = format!("matches {matching} alternatives, exactly one required");
                out.push(here.issue("oneOf", message));
            }
        }
        if let Some(forbidden) = keywords.not
            && self.holds(forbidden, here, walk, &mut Evaluated::default())?
        {
            out.push(here.issue("not", "matches a schema it must not"));
        }
        if let Some(condition) = keywords.condition {
            let branch = if self.holds(condition, here, walk, seen)? {
                keywords.then
            } else {
                keywords.otherwise
            };
            if let Some(branch) = branch {
                self.node(branch, here, walk, seen, out)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// `instance` held to `schema`, read from the bytes it is written in.
    fn issues(schema: &Value, instance: &Value) -> Vec<ValidationIssue> {
        Schema::compile(schema)
            .expect("the test's schema should compile")
            .check(instance, instance.to_string().len())
    }

    fn codes(schema: &Value, instance: &Value) -> Vec<String> {
        issues(schema, instance)
            .into_iter()
            .map(|i| i.code.into_owned())
            .collect()
    }

    #[test]
    fn a_local_ref_resolves_through_defs() {
        let schema = json!({
            "$defs": { "id": { "type": "string" } },
            "properties": { "id": { "$ref": "#/$defs/id" } }
        });
        assert_eq!(codes(&schema, &json!({"id": "x"})), [] as [String; 0]);
        assert_eq!(codes(&schema, &json!({"id": 1})), ["type"]);
        let escaped = json!({
            "$defs": { "a b": { "type": "null" } },
            "$ref": "#/$defs/a%20b"
        });
        assert_eq!(codes(&escaped, &json!(1)), ["type"]);
    }

    #[test]
    fn integer_admits_a_whole_float_and_refuses_a_fraction() {
        let schema = json!({ "type": "integer" });
        assert_eq!(codes(&schema, &json!(2.0)), [] as [String; 0]);
        assert_eq!(codes(&schema, &json!(2.5)), ["type"]);
    }

    #[test]
    fn composition_keywords_report_as_themselves() {
        let one = json!({ "oneOf": [{ "type": "string" }, { "type": "number" }] });
        assert_eq!(codes(&one, &json!("s")), [] as [String; 0]);
        assert_eq!(codes(&one, &json!(true)), ["oneOf"]);
        let not = json!({ "not": { "type": "null" } });
        assert_eq!(codes(&not, &json!(null)), ["not"]);
        let any = json!({ "anyOf": [{ "minimum": 10 }, { "maximum": 0 }] });
        assert_eq!(codes(&any, &json!(5)), ["anyOf"]);
    }

    #[test]
    fn a_false_schema_admits_nothing_and_a_pointer_escapes() {
        assert_eq!(codes(&json!(false), &json!(1)), ["false"]);
        let schema = json!({ "properties": { "a/b": { "type": "null" } } });
        let escaped = issues(&schema, &json!({"a/b": 1}));
        assert_eq!(escaped[0].path.as_deref(), Some("/a~1b"));
        let whole = issues(&json!(false), &json!(1));
        assert_eq!(whole[0].path.as_deref(), Some(""), "the whole document");
    }

    #[test]
    fn a_pattern_is_an_unanchored_search() {
        let schema = json!({ "pattern": "[A-Z]{2}\\d{4}" });
        assert_eq!(codes(&schema, &json!("ref SE1234 ok")), [] as [String; 0]);
        assert_eq!(codes(&schema, &json!("se1234")), ["pattern"]);
    }

    #[test]
    fn formats_are_asserted_not_annotated() {
        let of = |format: &str| json!({ "format": format });
        assert_eq!(codes(&of("date"), &json!("2026-09-07")), [] as [String; 0]);
        assert_eq!(codes(&of("date"), &json!("2026-13-07")), ["format"]);
        assert_eq!(codes(&of("date"), &json!("2026-02-31")), ["format"]);
        assert_eq!(codes(&of("date"), &json!("2026-02-29")), ["format"]);
        assert_eq!(codes(&of("date"), &json!("2028-02-29")), [] as [String; 0]);
        assert_eq!(codes(&of("time"), &json!("13:45:00Z")), [] as [String; 0]);
        assert_eq!(codes(&of("time"), &json!("25:45:00Z")), ["format"]);
        assert_eq!(
            codes(&of("date-time"), &json!("2026-09-07T13:45:00+02:00")),
            [] as [String; 0]
        );
        assert_eq!(
            codes(&of("date-time"), &json!("2026-02-31T13:45:00Z")),
            ["format"]
        );
        assert_eq!(
            codes(&of("email"), &json!("alice@example.com")),
            [] as [String; 0]
        );
        assert_eq!(codes(&of("email"), &json!("nobody")), ["format"]);
        assert_eq!(codes(&of("uri"), &json!("xmip:///")), [] as [String; 0]);
        assert_eq!(codes(&of("ipv6"), &json!("::1")), [] as [String; 0]);
        assert_eq!(
            codes(&of("uuid"), &json!("0192b6d4-7c3e-7f3a-9b2a-3d4e5f6a7b8c")),
            [] as [String; 0]
        );
        assert_eq!(codes(&of("uuid"), &json!("not-a-uuid")), ["format"]);
        assert_eq!(codes(&of("regex"), &json!("(")), ["format"]);
        assert_eq!(
            codes(&of("hostname-we-do-not-check"), &json!("anything")),
            [] as [String; 0]
        );
    }

    #[test]
    fn what_was_skipped_until_2026_12_29_is_held() {
        for (schema, instance, code) in [
            (
                json!({ "uniqueItems": true }),
                json!([1, 1.0]),
                "uniqueItems",
            ),
            (json!({ "multipleOf": 0.01 }), json!(19.995), "multipleOf"),
            (json!({ "minProperties": 1 }), json!({}), "minProperties"),
            (
                json!({ "maxProperties": 0 }),
                json!({"a": 1}),
                "maxProperties",
            ),
            (
                json!({ "contains": { "const": 1 } }),
                json!([2]),
                "contains",
            ),
            (
                json!({ "prefixItems": [{ "type": "null" }] }),
                json!([1]),
                "type",
            ),
            (
                json!({ "patternProperties": { "^a": false } }),
                json!({"ab": 1}),
                "false",
            ),
            (
                json!({ "propertyNames": { "maxLength": 1 } }),
                json!({"ab": 1}),
                "propertyNames",
            ),
            (
                json!({ "dependentRequired": { "a": ["b"] } }),
                json!({"a": 1}),
                "dependentRequired",
            ),
            (
                json!({ "if": { "minimum": 10 }, "then": { "multipleOf": 10 } }),
                json!(15),
                "multipleOf",
            ),
            (
                json!({ "allOf": [{ "properties": { "a": true } }], "unevaluatedProperties": false }),
                json!({"a": 1, "b": 2}),
                "unevaluatedProperties",
            ),
        ] {
            assert_eq!(codes(&schema, &instance), [code], "{schema}");
        }
    }
}
