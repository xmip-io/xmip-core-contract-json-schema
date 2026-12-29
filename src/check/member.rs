//! An object's members held to the keywords that look at them.

use super::{Evaluated, Here, Issues, Stop, Walk};
use crate::schema::{Members, Node, Schema};
use serde_json::{Map, Value};

impl Schema {
    pub(super) fn members<'v>(
        &self,
        keywords: &Members,
        (here, members): (Here<'v, '_>, &'v Map<String, Value>),
        walk: &mut Walk,
        seen: &mut Evaluated<'v>,
        out: &mut Issues,
    ) -> Result<(), Stop> {
        let missing = |name: &String, code, why: String, out: &mut Issues| {
            if !members.contains_key(name) {
                let there = Here {
                    place: &here.place.field(name),
                    ..here
                };
                out.push(there.issue(code, format!("missing property {name}{why}")));
            }
        };
        for name in &keywords.required {
            missing(name, "required", String::new(), out);
        }
        for (present, needs) in &keywords.requires {
            if members.contains_key(present) {
                for name in needs {
                    let why = format!(", which {present} requires");
                    missing(name, "dependentRequired", why, out);
                }
            }
        }
        for (present, schema) in &keywords.dependent {
            if members.contains_key(present) {
                self.node(*schema, here, walk, seen, out)?;
            }
        }
        let length = members.len() as u64;
        if let Some(min) = keywords.min.filter(|&min| length < min) {
            let message = format!("has {length} properties, at least {min} required");
            out.push(here.issue("minProperties", message));
        }
        if let Some(max) = keywords.max.filter(|&max| length > max) {
            let message = format!("has {length} properties, at most {max} allowed");
            out.push(here.issue("maxProperties", message));
        }
        for (name, value) in members {
            let member = Here {
                value,
                place: &here.place.field(name),
            };
            self.member(keywords, name, member, walk, seen, out)?;
        }
        let Some(unevaluated) = keywords.unevaluated.filter(|_| !seen.every_name) else {
            return Ok(());
        };
        for (name, value) in members {
            if !seen.names.contains(name.as_str()) {
                let member = Here {
                    value,
                    place: &here.place.field(name),
                };
                self.beyond(unevaluated, "unevaluatedProperties", member, walk, out)?;
            }
        }
        seen.every_name = true;
        Ok(())
    }

    /// One member, held to the schemas its name picks, and to
    /// `additionalProperties` where it picks none.
    fn member<'v>(
        &self,
        keywords: &Members,
        name: &'v str,
        member: Here<'v, '_>,
        walk: &mut Walk,
        seen: &mut Evaluated<'v>,
        out: &mut Issues,
    ) -> Result<(), Stop> {
        if let Some(names) = keywords.names {
            let value = Value::String(name.to_string());
            let named = Here {
                value: &value,
                place: member.place,
            };
            let mut departures = Vec::new();
            self.below(names, named, walk, &mut departures)?;
            if let Some(first) = departures.first() {
                let message = format!("has a name that {}", first.message);
                out.push(member.issue("propertyNames", message));
            }
        }
        let mut picked = false;
        if let Some(&schema) = keywords.properties.get(name) {
            picked = true;
            self.below(schema, member, walk, out)?;
        }
        for (pattern, schema) in &keywords.patterns {
            if pattern.is_match(name) {
                picked = true;
                self.below(*schema, member, walk, out)?;
            }
        }
        if let Some(additional) = keywords.additional.filter(|_| !picked) {
            picked = true;
            self.beyond(additional, "additionalProperties", member, walk, out)?;
        }
        if picked && self.keeps {
            seen.names.insert(name);
        }
        Ok(())
    }

    /// A member or an item no keyword names, held to the schema for such: the
    /// issue is that keyword's where the schema is `false`.
    pub(super) fn beyond(
        &self,
        schema: usize,
        code: &'static str,
        here: Here<'_, '_>,
        walk: &mut Walk,
        out: &mut Issues,
    ) -> Result<(), Stop> {
        if matches!(self.nodes[schema], Node::Nothing) {
            out.push(here.issue(code, "is not declared"));
            return Ok(());
        }
        self.below(schema, here, walk, out)
    }
}
