//! The compiler: each schema object once, however many references reach it,
//! so a recursive schema is a cycle in the list rather than an endless one;
//! and from a worklist, one schema after another, never by recursion.

use crate::dialect::Dialect;
use crate::format::Format;
use crate::number::Decimal;
use crate::pattern;
use crate::resource::Index;
use crate::schema::{Dynamic, Items, Keywords, Limits, Members, Node, Schema};
use contract::ContractError;
use regex::Regex;
use serde_json::{Map, Value};
use std::collections::HashMap;

/// `document` compiled, and the release it is written in.
pub(crate) fn compiled<'a>(
    document: &'a Value,
    beside: &[(&str, &'a Value)],
) -> Result<(Dialect, Schema), ContractError> {
    let index = Index::of(document, beside)?;
    let dialect = index.resources[0].dialect;
    let mut compiler = Compiler {
        index,
        nodes: Vec::new(),
        sources: Vec::new(),
        seen: HashMap::new(),
        names: Vec::new(),
        dynamic: HashMap::new(),
    };
    compiler.all(document)?;
    crate::chain::ordered(&compiler.nodes, &compiler.sources)?;
    let name = document
        .get(dialect.id())
        .or_else(|| document.get("title"))
        .and_then(Value::as_str)
        .unwrap_or("bound")
        .to_string();
    Ok((dialect, Schema::new(compiler.nodes, compiler.dynamic, name)))
}

struct Compiler<'a> {
    index: Index<'a>,
    nodes: Vec<Node>,
    /// The schema each node is compiled from, by id: those past
    /// `nodes.len()` are still to compile.
    sources: Vec<&'a Value>,
    seen: HashMap<*const Value, usize>,
    /// The dynamic anchors referred to, each by its number.
    names: Vec<&'a str>,
    dynamic: HashMap<(usize, usize), usize>,
}

impl<'a> Compiler<'a> {
    /// Compiles `document` as node 0, then every schema it reaches: those a
    /// dynamic reference may go to in any resource among them.
    fn all(&mut self, document: &'a Value) -> Result<(), ContractError> {
        self.node(document);
        loop {
            while let Some(&schema) = self.sources.get(self.nodes.len()) {
                let node = match schema {
                    Value::Bool(false) => Node::Nothing,
                    Value::Object(keywords) => {
                        let resource = self.index.resource_of(schema);
                        Node::Keywords(Box::new(self.keywords(keywords, resource)?))
                    }
                    _ => Node::Any,
                };
                self.nodes.push(node);
            }
            for name in 0..self.names.len() {
                for resource in 0..self.index.resources.len() {
                    let there = &self.index.resources[resource].dynamic;
                    if let Some(&schema) = there.get(self.names[name]) {
                        let id = self.node(schema);
                        self.dynamic.insert((resource, name), id);
                    }
                }
            }
            if self.sources.len() == self.nodes.len() {
                return Ok(());
            }
        }
    }

    /// The id of `schema`: the one it has, or the next, compiled in turn.
    fn node(&mut self, schema: &'a Value) -> usize {
        let sources = &mut self.sources;
        *self
            .seen
            .entry(std::ptr::from_ref(schema))
            .or_insert_with(|| {
                sources.push(schema);
                sources.len() - 1
            })
    }

    fn keywords(
        &mut self,
        keywords: &'a Map<String, Value>,
        resource: usize,
    ) -> Result<Keywords, ContractError> {
        let dialect = self.index.resources[resource].dialect;
        let asserts = self.index.resources[resource].asserts;
        let mut compiled = Keywords {
            resource,
            whole_is_integer: dialect > Dialect::Draft4,
            ..Keywords::default()
        };
        if let Some(reference) = text(keywords, "$ref") {
            let landed = self.index.landed(resource, reference)?;
            compiled.reference = Some(self.node(landed.schema));
            if dialect.hides_beside_a_reference() {
                return Ok(compiled);
            }
        }
        compiled.dynamic = self.dynamic(keywords, resource, dialect)?;
        compiled.all_of = self.list(keywords, "allOf");
        compiled.any_of = self.list(keywords, "anyOf");
        compiled.one_of = self.list(keywords, "oneOf");
        compiled.not = self.one(keywords, "not");
        if dialect >= Dialect::Draft7 {
            compiled.condition = self.one(keywords, "if");
            if compiled.condition.is_some() {
                compiled.then = self.one(keywords, "then");
                compiled.otherwise = self.one(keywords, "else");
            }
        }
        compiled.object = self.members(keywords, dialect, asserts)?;
        compiled.array = self.items(keywords, dialect, asserts);
        compiled.format = text(keywords, "format")
            .and_then(|name| Format::named(name, dialect).map(|format| (format, name.to_string())));
        if asserts {
            assertions(&mut compiled, keywords, dialect)?;
        }
        Ok(compiled)
    }

    /// The `$dynamicRef`, or 2019-09's `$recursiveRef`.
    fn dynamic(
        &mut self,
        keywords: &'a Map<String, Value>,
        resource: usize,
        dialect: Dialect,
    ) -> Result<Option<Dynamic>, ContractError> {
        let keyword = match dialect {
            Dialect::Draft2020 => "$dynamicRef",
            Dialect::Draft2019 => "$recursiveRef",
            _ => return Ok(None),
        };
        let Some(reference) = text(keywords, keyword) else {
            return Ok(None);
        };
        let landed = self.index.landed(resource, reference)?;
        let name = landed.dynamic.map(|name| {
            self.names
                .iter()
                .position(|&known| known == name)
                .unwrap_or_else(|| {
                    self.names.push(name);
                    self.names.len() - 1
                })
        });
        Ok(Some(Dynamic {
            landed: self.node(landed.schema),
            name,
        }))
    }

    fn members(
        &mut self,
        keywords: &'a Map<String, Value>,
        dialect: Dialect,
        asserts: bool,
    ) -> Result<Members, ContractError> {
        let mut members = Members {
            additional: self.one(keywords, "additionalProperties"),
            ..Members::default()
        };
        for (name, schema) in named(keywords, "properties") {
            let id = self.node(schema);
            members.properties.insert(name.clone(), id);
        }
        for (name, schema) in named(keywords, "patternProperties") {
            members
                .patterns
                .push((expression(name)?, self.node(schema)));
        }
        if dialect >= Dialect::Draft6 {
            members.names = self.one(keywords, "propertyNames");
        }
        // `dependencies` was one keyword until 2019-09 made it two; schemas
        // still write it, and to skip it would pass what they refuse.
        for (name, needs) in named(keywords, "dependencies") {
            match needs {
                Value::Array(_) => members.requires.push((name.clone(), texts(needs))),
                _ => members.dependent.push((name.clone(), self.node(needs))),
            }
        }
        if dialect >= Dialect::Draft2019 {
            for (name, schema) in named(keywords, "dependentSchemas") {
                members.dependent.push((name.clone(), self.node(schema)));
            }
            members.unevaluated = self.one(keywords, "unevaluatedProperties");
        }
        if asserts {
            members.min = count(keywords, "minProperties");
            members.max = count(keywords, "maxProperties");
            members.required = keywords.get("required").map_or_default(texts);
            if dialect >= Dialect::Draft2019 {
                for (name, needs) in named(keywords, "dependentRequired") {
                    members.requires.push((name.clone(), texts(needs)));
                }
            }
        }
        Ok(members)
    }

    fn items(
        &mut self,
        keywords: &'a Map<String, Value>,
        dialect: Dialect,
        asserts: bool,
    ) -> Items {
        let mut items = Items::default();
        if dialect == Dialect::Draft2020 {
            items.first = self.list(keywords, "prefixItems");
            items.rest = self.one(keywords, "items");
        } else if keywords.get("items").is_some_and(Value::is_array) {
            items.first = self.list(keywords, "items");
            items.rest = self.one(keywords, "additionalItems");
        } else {
            items.rest = self.one(keywords, "items");
        }
        if dialect >= Dialect::Draft6 {
            items.contains = self.one(keywords, "contains");
        }
        items.contains_evaluates = dialect == Dialect::Draft2020;
        if dialect >= Dialect::Draft2019 {
            items.unevaluated = self.one(keywords, "unevaluatedItems");
        }
        if asserts {
            items.min = count(keywords, "minItems");
            items.max = count(keywords, "maxItems");
            items.unique = keywords.get("uniqueItems") == Some(&Value::Bool(true));
            if dialect >= Dialect::Draft2019 {
                items.min_contains = count(keywords, "minContains");
                items.max_contains = count(keywords, "maxContains");
            }
        }
        items
    }

    /// The node of the schema `keyword` holds.
    fn one(&mut self, keywords: &'a Map<String, Value>, keyword: &str) -> Option<usize> {
        keywords.get(keyword).map(|schema| self.node(schema))
    }

    /// The nodes of the schemas `keyword` lists.
    fn list(&mut self, keywords: &'a Map<String, Value>, keyword: &str) -> Vec<usize> {
        keywords
            .get(keyword)
            .and_then(Value::as_array)
            .map_or_default(|schemas| schemas.iter().map(|schema| self.node(schema)).collect())
    }
}

/// The keywords that assert something of the instance itself.
fn assertions(
    compiled: &mut Keywords,
    keywords: &Map<String, Value>,
    dialect: Dialect,
) -> Result<(), ContractError> {
    compiled.types = keywords.get("type").map(|types| {
        let allowed = types
            .as_str()
            .map_or_else(|| texts(types), |one| vec![one.to_string()]);
        let listed = allowed.join(" or ");
        (allowed, listed)
    });
    compiled.enumeration = keywords.get("enum").and_then(Value::as_array).cloned();
    if dialect >= Dialect::Draft6 {
        compiled.constant = keywords.get("const").cloned();
    }
    compiled.min_length = count(keywords, "minLength");
    compiled.max_length = count(keywords, "maxLength");
    compiled.pattern = text(keywords, "pattern").map(expression).transpose()?;
    let mut limits = Limits {
        multiple_of: number(keywords, "multipleOf"),
        min: number(keywords, "minimum"),
        max: number(keywords, "maximum"),
        above: number(keywords, "exclusiveMinimum"),
        below: number(keywords, "exclusiveMaximum"),
    };
    // Draft-04 says of the limit itself whether it is left out.
    if keywords.get("exclusiveMinimum") == Some(&Value::Bool(true)) {
        limits.above = limits.min.take();
    }
    if keywords.get("exclusiveMaximum") == Some(&Value::Bool(true)) {
        limits.below = limits.max.take();
    }
    compiled.number = limits;
    Ok(())
}

fn text<'a>(keywords: &'a Map<String, Value>, keyword: &str) -> Option<&'a str> {
    keywords.get(keyword).and_then(Value::as_str)
}

/// The texts a list holds.
fn texts(list: &Value) -> Vec<String> {
    list.as_array().map_or_default(|list| {
        list.iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect()
    })
}

/// What `keyword` holds by name.
fn named<'a>(
    keywords: &'a Map<String, Value>,
    keyword: &str,
) -> impl Iterator<Item = (&'a String, &'a Value)> {
    keywords
        .get(keyword)
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
}

fn number(keywords: &Map<String, Value>, keyword: &str) -> Option<Decimal> {
    match keywords.get(keyword) {
        Some(Value::Number(number)) => Some(Decimal::of(number)),
        _ => None,
    }
}

/// A count, which may be written 2.0.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a whole number above zero, and one past 2^64 counts as the most there is"
)]
fn count(keywords: &Map<String, Value>, keyword: &str) -> Option<u64> {
    let count = keywords.get(keyword)?;
    count.as_u64().or_else(|| {
        count
            .as_f64()
            .filter(|count| *count >= 0.0 && count.fract() == 0.0)
            .map(|count| count as u64)
    })
}

/// `pattern` compiled, a refusal naming it.
fn expression(pattern: &str) -> Result<Regex, ContractError> {
    pattern::compiled(pattern)
        .map_err(|why| ContractError::new(format!("the schema's pattern {pattern:?} {why}")))
}
