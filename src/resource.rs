//! Where the schemas of a document are: every schema resource in it, one for
//! each `$id`, with the anchors it names, and what a reference from inside
//! one lands on (JSON Schema Core 2020-12, sections 8 and 9).
//!
//! The document is walked by the keywords that hold schemas, so an `$id`
//! inside an `enum` or an unknown keyword names nothing. The walk works from a
//! list, never by recursion. A reference that lands in no resource here is one
//! to another document: refused, never fetched (ADR-0045).

use crate::dialect::{self, Dialect};
use codec::uri;
use contract::ContractError;
use serde_json::{Map, Value};
use std::collections::HashMap;

/// The keywords whose value is one schema.
const ONE: &[&str] = &[
    "additionalItems",
    "additionalProperties",
    "contains",
    "contentSchema",
    "else",
    "if",
    "items",
    "not",
    "propertyNames",
    "then",
    "unevaluatedItems",
    "unevaluatedProperties",
];
/// The keywords whose value is a list of schemas.
const LIST: &[&str] = &["allOf", "anyOf", "items", "oneOf", "prefixItems"];
/// The keywords whose value is schemas by name.
const NAMED: &[&str] = &[
    "$defs",
    "definitions",
    "dependencies",
    "dependentSchemas",
    "patternProperties",
    "properties",
];

/// One schema resource: a document's root, or a schema with an `$id`.
#[derive(Debug)]
pub(crate) struct Resource<'a> {
    pub uri: String,
    pub root: &'a Value,
    pub dialect: Dialect,
    /// Whether the dialect asserts: false of a meta-schema of the author's own
    /// whose `$vocabulary` leaves the validation vocabulary out.
    pub asserts: bool,
    anchors: HashMap<&'a str, &'a Value>,
    /// Its `$dynamicAnchor`s; `$recursiveAnchor` is one with no name.
    pub dynamic: HashMap<&'a str, &'a Value>,
}

/// What a reference lands on.
#[derive(Debug)]
pub(crate) struct Landed<'a> {
    pub schema: &'a Value,
    /// The dynamic anchor it was reached by, when it was.
    pub dynamic: Option<&'a str>,
}

/// Every resource of a schema document and of those it is bound with.
#[derive(Debug, Default)]
pub(crate) struct Index<'a> {
    pub resources: Vec<Resource<'a>>,
    by_uri: HashMap<String, usize>,
    /// The resource each schema walked is in, by the schema's place in memory.
    of: HashMap<*const Value, usize>,
    /// Documents that may be referred to and are walked once they are.
    beside: Vec<(String, &'a Value)>,
}

impl<'a> Index<'a> {
    /// The index of `document`, which may refer to those `beside` it, each by
    /// the address it is given under.
    pub(crate) fn of(
        document: &'a Value,
        beside: &[(&str, &'a Value)],
    ) -> Result<Self, ContractError> {
        let mut index = Self {
            beside: beside
                .iter()
                .map(|&(uri, document)| (bare(uri).to_string(), document))
                .collect(),
            ..Self::default()
        };
        index.document("", document)?;
        Ok(index)
    }

    /// The resource `schema` is in.
    pub(crate) fn resource_of(&self, schema: &Value) -> usize {
        self.of
            .get(&std::ptr::from_ref(schema))
            .copied()
            .unwrap_or_default()
    }

    /// Walks a whole document known by `uri`.
    fn document(&mut self, uri: &str, root: &'a Value) -> Result<usize, ContractError> {
        let first = self.resource(uri.to_string(), root, None)?;
        self.by_uri.entry(uri.to_string()).or_insert(first);
        self.walk(root, first)?;
        Ok(first)
    }

    /// A new resource rooted at `root`, of the dialect its `$schema` names,
    /// else of the one it is `within`, else of the newest.
    fn resource(
        &mut self,
        uri: String,
        root: &'a Value,
        within: Option<usize>,
    ) -> Result<usize, ContractError> {
        let (dialect, asserts) = match root.get("$schema").and_then(Value::as_str) {
            Some(named) => self.dialect(named)?,
            None => within.map_or((Dialect::Draft2020, true), |within| {
                let within = &self.resources[within];
                (within.dialect, within.asserts)
            }),
        };
        self.resources.push(Resource {
            uri,
            root,
            dialect,
            asserts,
            anchors: HashMap::new(),
            dynamic: HashMap::new(),
        });
        Ok(self.resources.len() - 1)
    }

    /// The dialect a `$schema` names, and whether it asserts: a release's, or
    /// a meta-schema's beside the document, by the vocabularies it takes up.
    fn dialect(&self, named: &str) -> Result<(Dialect, bool), ContractError> {
        if let Some(dialect) = Dialect::at(named) {
            return Ok((dialect, true));
        }
        let vocabularies = self
            .beside
            .iter()
            .find(|(uri, _)| uri == bare(named))
            .and_then(|(_, metaschema)| metaschema.get("$vocabulary"))
            .and_then(Value::as_object);
        let Some(vocabularies) = vocabularies else {
            return Err(ContractError::new(format!(
                "the schema is written in '{named}', which is no JSON Schema release \
                 read here: 2020-12, 2019-09, draft-07, draft-06 or draft-04"
            )));
        };
        let known = |uri: &str| {
            ["2020-12", "2019-09"].iter().any(|release| {
                uri.starts_with(&format!("https://json-schema.org/draft/{release}/"))
            })
        };
        let foreign = vocabularies
            .iter()
            .find(|(uri, needed)| !known(uri) && needed.as_bool() == Some(true));
        if let Some((uri, _)) = foreign {
            return Err(ContractError::new(format!(
                "the schema needs the vocabulary '{uri}', which Xmip does not read"
            )));
        }
        let older = vocabularies.keys().any(|uri| uri.contains("/2019-09/"));
        Ok((
            if older {
                Dialect::Draft2019
            } else {
                Dialect::Draft2020
            },
            vocabularies.keys().any(|uri| uri.ends_with("/validation")),
        ))
    }

    /// Finds every resource and anchor in `schema`, which is in `resource`.
    fn walk(&mut self, schema: &'a Value, resource: usize) -> Result<(), ContractError> {
        let mut left = vec![(schema, resource)];
        while let Some((schema, within)) = left.pop() {
            let Value::Object(keywords) = schema else {
                self.of.insert(std::ptr::from_ref(schema), within);
                continue;
            };
            let resource = self.named(schema, keywords, within)?;
            self.of.insert(std::ptr::from_ref(schema), resource);
            let children = keywords.iter().flat_map(|(keyword, value)| {
                let keyword = keyword.as_str();
                let one = ONE.contains(&keyword).then_some(value);
                let list = LIST.contains(&keyword).then(|| value.as_array()).flatten();
                let named = NAMED
                    .contains(&keyword)
                    .then(|| value.as_object())
                    .flatten();
                one.into_iter()
                    .chain(list.into_iter().flatten())
                    .chain(named.into_iter().flat_map(Map::values))
            });
            left.extend(
                children
                    .filter(|child| child.is_object() || child.is_boolean())
                    .map(|child| (child, resource)),
            );
        }
        Ok(())
    }

    /// Takes up the names `schema` gives itself, and says the resource it is
    /// in: a new one where it has an `$id`.
    fn named(
        &mut self,
        schema: &'a Value,
        keywords: &'a Map<String, Value>,
        within: usize,
    ) -> Result<usize, ContractError> {
        let text = |keyword: &str| keywords.get(keyword).and_then(Value::as_str);
        let written = text("$schema")
            .and_then(Dialect::at)
            .unwrap_or(self.resources[within].dialect);
        let mut resource = within;
        let hidden = written.hides_beside_a_reference() && keywords.contains_key("$ref");
        if let Some(id) = text(written.id()).filter(|_| !hidden) {
            let (address, fragment) = id.split_once('#').unwrap_or((id, ""));
            if !address.is_empty() {
                let uri = uri::joined(&self.resources[within].uri, address);
                if std::ptr::eq(self.resources[within].root, schema) {
                    self.resources[within].uri.clone_from(&uri);
                } else {
                    resource = self.resource(uri.clone(), schema, Some(within))?;
                }
                self.by_uri.entry(uri).or_insert(resource);
            }
            // Until 2019-09 an anchor was an `$id` of a fragment alone.
            if !fragment.is_empty() && written <= Dialect::Draft7 {
                self.resources[resource].anchors.insert(fragment, schema);
            }
        }
        let dialect = self.resources[resource].dialect;
        let names = &mut self.resources[resource];
        if dialect >= Dialect::Draft2019
            && let Some(anchor) = text("$anchor")
        {
            names.anchors.insert(anchor, schema);
        }
        if dialect == Dialect::Draft2020
            && let Some(anchor) = text("$dynamicAnchor")
        {
            names.anchors.insert(anchor, schema);
            names.dynamic.insert(anchor, schema);
        }
        if dialect == Dialect::Draft2019
            && keywords.get("$recursiveAnchor") == Some(&Value::Bool(true))
            && std::ptr::eq(names.root, schema)
        {
            names.dynamic.insert("", schema);
        }
        Ok(resource)
    }

    /// What `reference` lands on from inside the resource `from`.
    ///
    /// # Errors
    /// It lands nowhere: in no document here, or on nothing in it.
    pub(crate) fn landed(
        &mut self,
        from: usize,
        reference: &str,
    ) -> Result<Landed<'a>, ContractError> {
        let whole = uri::joined(&self.resources[from].uri, reference);
        let (address, fragment) = whole.split_once('#').unwrap_or((&whole, ""));
        let Some(resource) = self.found(address)? else {
            return Err(outside(reference, address));
        };
        let there = &self.resources[resource];
        let fragment = codec::percent::decode(fragment);
        let nowhere = || {
            ContractError::new(format!(
                "the schema refers to '{reference}', which lands on nothing in it"
            ))
        };
        if fragment.is_empty() {
            return Ok(Landed {
                schema: there.root,
                dynamic: there.dynamic.contains_key("").then_some(""),
            });
        }
        if !fragment.starts_with('/') {
            let schema = *there.anchors.get(fragment.as_str()).ok_or_else(nowhere)?;
            let dynamic = there
                .dynamic
                .get_key_value(fragment.as_str())
                .map(|(&name, _)| name);
            return Ok(Landed { schema, dynamic });
        }
        let schema = there.root.pointer(&fragment).ok_or_else(nowhere)?;
        // A pointer may land where no keyword holds a schema: it is one now.
        if !self.of.contains_key(&std::ptr::from_ref(schema)) {
            self.walk(schema, resource)?;
        }
        Ok(Landed {
            schema,
            dynamic: None,
        })
    }

    /// The resource at `address`, a document beside this one or built in
    /// walked the first time it is asked for.
    fn found(&mut self, address: &str) -> Result<Option<usize>, ContractError> {
        if let Some(&resource) = self.by_uri.get(address) {
            return Ok(Some(resource));
        }
        let beside = self.beside.iter().find(|(uri, _)| uri == address);
        let document = beside
            .map(|&(_, document)| document)
            .or_else(|| dialect::document(address));
        document
            .map(|document| self.document(address, document))
            .transpose()
    }
}

/// `uri` without an empty fragment, which says nothing.
fn bare(uri: &str) -> &str {
    uri.strip_suffix('#').unwrap_or(uri)
}

/// The refusal of a reference to another document.
fn outside(reference: &str, address: &str) -> ContractError {
    ContractError::new(if address.contains("://") {
        format!(
            "the schema refers to '{reference}' over a network, which Xmip never fetches; \
             bundle it into the schema under $defs"
        )
    } else {
        format!(
            "the schema refers to '{reference}' in another document, which is not followed; \
             bundle it into the schema under $defs"
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_id_is_a_resource_only_where_a_schema_stands() {
        let document = json!({
            "$id": "https://example.test/root.json",
            "$defs": {
                "a": { "$id": "a.json", "$anchor": "here", "type": "string" },
                "b": { "enum": [{ "$id": "https://example.test/b.json" }] }
            }
        });
        let mut index = Index::of(&document, &[]).expect("the document should be walked");
        assert_eq!(index.resources.len(), 2);
        for reference in ["a.json", "a.json#here", "#/$defs/a", "/a.json#"] {
            let landed = index.landed(0, reference).expect("it should land");
            assert_eq!(landed.schema["type"], "string", "{reference}");
        }
        assert!(index.landed(0, "b.json").is_err());
        assert!(
            index.landed(0, "#here").is_err(),
            "another resource's anchor"
        );
        assert!(index.landed(1, "#here").is_ok());
    }

    #[test]
    fn a_dialect_no_release_has_is_refused_by_name() {
        let document = json!({ "$schema": "https://example.test/my-own" });
        let refused = Index::of(&document, &[]).expect_err("it should be refused");
        assert!(refused.message.contains("https://example.test/my-own"));
    }
}
