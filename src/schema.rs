//! A JSON Schema, compiled once when it is bound: the whole of 2020-12, and
//! of the releases before it back to draft-04, each as its `$schema` names
//! it (`crate::dialect`).
//!
//! The schema is read once, into a list of [`Node`]s: every keyword looked
//! up, every reference landed ([`crate::resource`]), every `pattern` compiled
//! to its automaton. A Stream is then held to the list ([`crate::check`])
//! without reading the schema document again.
//!
//! A schema that is not one is refused when it is bound, never at a Message:
//! it is held to its own release's meta-schema, so a `minimum` written as text
//! or an `items` of the wrong form is named, and a reference that lands
//! nowhere, a pattern no automaton runs and a release not read here are
//! refused by name.
//!
//! `format` is an assertion here, not an annotation, because a Location that
//! names a format means it ([`crate::format`]); one no release names is
//! ignored, as the specification requires. `contentEncoding`,
//! `contentMediaType` and `contentSchema` are annotations, as it says.
//!
//! The compiler works from a list, never by recursion, and a schema that
//! would hold one place in the instance to itself for ever, or to too long
//! a chain, is refused when bound ([`crate::chain`]), so a long schema is
//! read in the same stack as a short one.

use crate::compile;
use crate::format::Format;
use crate::number::Decimal;
use contract::ContractError;
use regex::Regex;
use serde_json::Value;
use std::collections::HashMap;

/// The most departures of a schema from its meta-schema a refusal names.
const NAMED: usize = 3;

/// A bound JSON Schema, compiled.
#[derive(Debug)]
pub struct Schema {
    pub(crate) nodes: Vec<Node>,
    /// The node a dynamic reference by a name, counted, goes to in a resource.
    pub(crate) dynamic: HashMap<(usize, usize), usize>,
    /// Whether any keyword asks what the others evaluated, which costs
    /// keeping it.
    pub(crate) keeps: bool,
    name: String,
}

/// One schema in the list; the root is node 0.
#[derive(Debug)]
pub(crate) enum Node {
    /// `true`: admits everything.
    Any,
    /// `false`: admits nothing.
    Nothing,
    Keywords(Box<Keywords>),
}

impl Node {
    /// The keywords this node carries, when it carries any.
    pub(crate) fn keywords(&self) -> Option<&Keywords> {
        match self {
            Self::Keywords(keywords) => Some(keywords),
            Self::Any | Self::Nothing => None,
        }
    }

    /// The nodes held to the same place in the instance as this one: its
    /// `$ref`, `allOf`, `anyOf`, `oneOf`, `not`, `if`, `then`, `else` and
    /// `dependentSchemas`, followed without descending, so they must end, and
    /// within [`crate::chain::DEPTH`]. Where a dynamic reference goes is known
    /// only at a Message; the check's own bound ends one that never does.
    pub(crate) fn in_place(&self) -> impl Iterator<Item = usize> + '_ {
        self.keywords().into_iter().flat_map(|keywords| {
            keywords
                .reference
                .into_iter()
                .chain(keywords.all_of.iter().copied())
                .chain(keywords.any_of.iter().copied())
                .chain(keywords.one_of.iter().copied())
                .chain(keywords.not)
                .chain(keywords.condition)
                .chain(keywords.then)
                .chain(keywords.otherwise)
                .chain(keywords.object.dependent.iter().map(|&(_, id)| id))
        })
    }
}

/// A `$dynamicRef` or `$recursiveRef`: the node it lands on, and the name, by
/// its number, an outer resource may take it over by.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Dynamic {
    pub landed: usize,
    pub name: Option<usize>,
}

/// The keywords one schema object carries, each read once.
#[derive(Debug, Default)]
pub(crate) struct Keywords {
    /// The resource the schema is in, which a dynamic reference looks back
    /// through.
    pub resource: usize,
    pub reference: Option<usize>,
    pub dynamic: Option<Dynamic>,
    /// The type names `type` allows, and how a message lists them.
    pub types: Option<(Vec<String>, String)>,
    /// Whether 1.0 is an integer: not in draft-04.
    pub whole_is_integer: bool,
    pub enumeration: Option<Vec<Value>>,
    pub constant: Option<Value>,
    pub object: Members,
    pub array: Items,
    pub min_length: Option<u64>,
    pub max_length: Option<u64>,
    pub pattern: Option<Regex>,
    /// A `format` this contract asserts, and its name.
    pub format: Option<(Format, String)>,
    pub number: Limits,
    pub all_of: Vec<usize>,
    pub any_of: Vec<usize>,
    pub one_of: Vec<usize>,
    pub not: Option<usize>,
    /// `if`, and what holds where it does and where it does not.
    pub condition: Option<usize>,
    pub then: Option<usize>,
    pub otherwise: Option<usize>,
}

/// The keywords that look at an object.
#[derive(Debug, Default)]
pub(crate) struct Members {
    pub required: Vec<String>,
    /// `dependentRequired`: the names a member's presence requires.
    pub requires: Vec<(String, Vec<String>)>,
    /// `dependentSchemas`: the schema a member's presence holds the object to.
    pub dependent: Vec<(String, usize)>,
    pub min: Option<u64>,
    pub max: Option<u64>,
    pub names: Option<usize>,
    pub properties: HashMap<String, usize>,
    pub patterns: Vec<(Regex, usize)>,
    pub additional: Option<usize>,
    pub unevaluated: Option<usize>,
}

/// The keywords that look at an array.
#[derive(Debug, Default)]
pub(crate) struct Items {
    pub min: Option<u64>,
    pub max: Option<u64>,
    pub unique: bool,
    /// `prefixItems`, the first items one by one.
    pub first: Vec<usize>,
    /// The items after them.
    pub rest: Option<usize>,
    pub contains: Option<usize>,
    pub min_contains: Option<u64>,
    pub max_contains: Option<u64>,
    /// Whether an item `contains` matches counts as evaluated: from 2020-12.
    pub contains_evaluates: bool,
    pub unevaluated: Option<usize>,
}

/// The keywords that look at a number.
#[derive(Debug, Default)]
pub(crate) struct Limits {
    pub multiple_of: Option<Decimal>,
    pub min: Option<Decimal>,
    pub max: Option<Decimal>,
    pub above: Option<Decimal>,
    pub below: Option<Decimal>,
}

impl Schema {
    /// Compile `document` as a JSON Schema.
    ///
    /// # Errors
    /// The document must itself be a JSON Schema, by the meta-schema of the
    /// release it is written in, whose every reference lands inside it or in a
    /// meta-schema. A reference to another document is refused, one over a
    /// network by name: Xmip fetches nothing a schema names (ADR-0045, offline
    /// is the default). So is a schema that holds a place in the instance to
    /// itself without descending, naming the `$ref` that closes the cycle, and
    /// one that holds a place to more than [`crate::chain::DEPTH`] schemas in a
    /// chain.
    pub fn compile(document: &Value) -> Result<Self, ContractError> {
        Self::beside(document, &[])
    }

    /// As [`Schema::compile`], where the schema may refer to the documents
    /// `beside` it, each by the address it is given under.
    ///
    /// # Errors
    /// As [`Schema::compile`].
    pub fn beside(document: &Value, beside: &[(&str, &Value)]) -> Result<Self, ContractError> {
        if !(document.is_object() || document.is_boolean()) {
            return Err(ContractError::new(
                "a JSON Schema is an object or a boolean",
            ));
        }
        let (dialect, schema) = compile::compiled(document, beside)?;
        let mut departures = dialect
            .metaschema()
            .check(document, document.to_string().len());
        departures.truncate(NAMED);
        if departures.is_empty() {
            return Ok(schema);
        }
        let named: Vec<String> = departures
            .iter()
            .map(|issue| {
                let place = issue.path.as_deref().filter(|path| !path.is_empty());
                format!("{} {}", place.unwrap_or("the schema"), issue.message)
            })
            .collect();
        Err(ContractError::new(format!(
            "the schema is not one of {}: {}",
            dialect.uri(),
            named.join("; ")
        )))
    }

    /// A schema known to be one, a meta-schema, compiled.
    pub(crate) fn unchecked(
        document: &Value,
        beside: &[(&str, &Value)],
    ) -> Result<Self, ContractError> {
        compile::compiled(document, beside).map(|(_, schema)| schema)
    }

    pub(crate) fn new(
        nodes: Vec<Node>,
        dynamic: HashMap<(usize, usize), usize>,
        name: String,
    ) -> Self {
        let keeps = nodes.iter().filter_map(Node::keywords).any(|keywords| {
            keywords.object.unevaluated.is_some() || keywords.array.unevaluated.is_some()
        });
        Self {
            nodes,
            dynamic,
            keeps,
            name,
        }
    }

    /// The schema's `$id`, else its `title`, else `bound`.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn refused(schema: &Value) -> String {
        Schema::compile(schema)
            .expect_err("the schema should be refused")
            .to_string()
    }

    #[test]
    fn a_reference_outside_the_schema_is_refused_and_never_fetched() {
        let remote = json!({ "properties": { "a": { "$ref": "https://example.test/a.json" } } });
        assert!(refused(&remote).contains("over a network"));
        let other = json!({ "items": { "$ref": "common.json#/$defs/id" } });
        assert!(refused(&other).contains("another document"));
        assert!(refused(&json!({ "$ref": "#/$defs/nowhere" })).contains("'#/$defs/nowhere'"));
        let bundled = json!({
            "$ref": "https://example.test/a.json",
            "$defs": { "a": { "$id": "https://example.test/a.json", "type": "string" } }
        });
        assert!(Schema::compile(&bundled).is_ok(), "bundled under $defs");
    }

    #[test]
    fn a_schema_that_is_not_one_is_refused_at_bind_naming_the_place() {
        let text = refused(&json!({ "properties": { "a": { "minimum": "5" } } }));
        assert!(text.contains("/properties/a/minimum is string"), "{text}");
        let legacy = refused(&json!({ "items": [{ "type": "string" }] }));
        assert!(
            legacy.contains("/items") && legacy.contains("2020-12"),
            "{legacy}"
        );
        let named = json!({
            "$schema": "http://json-schema.org/draft-07/schema#",
            "items": [{ "type": "string" }]
        });
        assert!(Schema::compile(&named).is_ok(), "draft-07 writes them so");
        assert!(refused(&json!({ "pattern": "(" })).contains("is not a pattern"));
        assert!(refused(&json!({ "pattern": "^(?!a)" })).contains("a look-ahead"));
        assert!(refused(&json!({ "$schema": "urn:mine" })).contains("urn:mine"));
    }

    #[test]
    fn a_schema_is_an_object_or_a_boolean_and_is_named_by_id_or_title() {
        assert!(Schema::compile(&json!("no")).is_err());
        let admitting = Schema::compile(&json!(true)).expect("true should be a schema");
        assert_eq!(admitting.name(), "bound");
        let titled = json!({ "title": "order", "$id": "urn:order" });
        assert_eq!(
            Schema::compile(&titled)
                .expect("a titled schema should compile")
                .name(),
            "urn:order"
        );
    }

    #[test]
    fn a_recursive_schema_compiles_each_object_once() {
        let tree = json!({
            "$defs": { "node": { "properties": { "children": {
                "items": { "$ref": "#/$defs/node" } } } } },
            "$ref": "#/$defs/node"
        });
        let schema = Schema::compile(&tree).expect("a recursive schema should compile");
        // The root, node, children and its items: four objects, four nodes.
        assert_eq!(schema.nodes.len(), 4);
    }
}
