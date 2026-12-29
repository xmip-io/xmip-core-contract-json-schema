//! An array's items held to the keywords that look at them.

use super::{Evaluated, Here, Issues, Stop, Walk};
use crate::same;
use crate::schema::{Items, Schema};
use serde_json::Value;

impl Schema {
    pub(super) fn items<'v>(
        &self,
        keywords: &Items,
        (here, items): (Here<'v, '_>, &'v [Value]),
        walk: &mut Walk,
        seen: &mut Evaluated<'v>,
        out: &mut Issues,
    ) -> Result<(), Stop> {
        let length = items.len() as u64;
        if let Some(min) = keywords.min.filter(|&min| length < min) {
            let message = format!("has {length} items, at least {min} required");
            out.push(here.issue("minItems", message));
        }
        if let Some(max) = keywords.max.filter(|&max| length > max) {
            let message = format!("has {length} items, at most {max} allowed");
            out.push(here.issue("maxItems", message));
        }
        if keywords.unique
            && let Some((first, again)) = same::twice(items)
        {
            let message = format!("item {again} is the same as item {first}");
            out.push(here.issue("uniqueItems", message));
        }
        for ((index, value), &schema) in items.iter().enumerate().zip(&keywords.first) {
            let item = Here {
                value,
                place: &here.place.index(index),
            };
            self.below(schema, item, walk, out)?;
        }
        seen.to = seen.to.max(keywords.first.len());
        if let Some(rest) = keywords.rest {
            for (index, value) in items.iter().enumerate().skip(keywords.first.len()) {
                let item = Here {
                    value,
                    place: &here.place.index(index),
                };
                self.beyond(rest, "items", item, walk, out)?;
            }
            seen.every_item = true;
        }
        self.contains(keywords, (here, items), walk, seen, out)?;
        let Some(unevaluated) = keywords.unevaluated.filter(|_| !seen.every_item) else {
            return Ok(());
        };
        for (index, value) in items.iter().enumerate().skip(seen.to) {
            if !seen.items.contains(&index) {
                let item = Here {
                    value,
                    place: &here.place.index(index),
                };
                self.beyond(unevaluated, "unevaluatedItems", item, walk, out)?;
            }
        }
        seen.every_item = true;
        Ok(())
    }

    /// How many items `contains` matches, held to the numbers wanted.
    fn contains<'v>(
        &self,
        keywords: &Items,
        (here, items): (Here<'v, '_>, &'v [Value]),
        walk: &mut Walk,
        seen: &mut Evaluated<'v>,
        out: &mut Issues,
    ) -> Result<(), Stop> {
        let Some(wanted) = keywords.contains else {
            return Ok(());
        };
        let mut matching = 0_u64;
        for (index, value) in items.iter().enumerate() {
            let item = Here {
                value,
                place: &here.place.index(index),
            };
            if self.holds(wanted, item, walk, &mut Evaluated::default())? {
                matching += 1;
                if keywords.contains_evaluates && self.keeps {
                    seen.items.insert(index);
                }
            }
        }
        let min = keywords.min_contains.unwrap_or(1);
        if matching < min {
            let code = if keywords.min_contains.is_some() {
                "minContains"
            } else {
                "contains"
            };
            let message = format!("has {matching} items of the kind required, at least {min} are");
            out.push(here.issue(code, message));
        }
        if let Some(max) = keywords.max_contains.filter(|&max| matching > max) {
            let message = format!("has {matching} items of a kind of which {max} are allowed");
            out.push(here.issue("maxContains", message));
        }
        Ok(())
    }
}
