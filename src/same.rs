//! When two JSON values are the same value: `enum`, `const` and `uniqueItems`
//! ask it. Numbers are the same by their value, 1 and 1.0 alike, and an
//! object's members in any order (JSON Schema Core 2020-12, section 4.2.2).

use crate::number::Decimal;
use serde_json::Value;
use std::collections::HashMap;
use std::hash::{BuildHasher, Hash, Hasher, RandomState};

/// Whether `one` and `other` are the same value.
pub(crate) fn same(one: &Value, other: &Value) -> bool {
    match (one, other) {
        (Value::Number(one), Value::Number(other)) => {
            one == other || Decimal::of(one) == Decimal::of(other)
        }
        (Value::Array(one), Value::Array(other)) => {
            one.len() == other.len() && one.iter().zip(other).all(|(one, other)| same(one, other))
        }
        (Value::Object(one), Value::Object(other)) => {
            one.len() == other.len()
                && one
                    .iter()
                    .all(|(name, value)| other.get(name).is_some_and(|there| same(value, there)))
        }
        _ => one == other,
    }
}

/// The first two items of `items` that are the same value, by their places.
/// Each is looked up by a hash whose key is drawn anew, so a sender cannot
/// make a long array cost its square.
pub(crate) fn twice(items: &[Value]) -> Option<(usize, usize)> {
    let state = RandomState::new();
    let mut seen: HashMap<u64, Vec<usize>> = HashMap::with_capacity(items.len());
    for (at, item) in items.iter().enumerate() {
        let alike = seen.entry(hashed(&state, item)).or_default();
        if let Some(&before) = alike.iter().find(|&&before| same(&items[before], item)) {
            return Some((before, at));
        }
        alike.push(at);
    }
    None
}

/// A hash the same for every value [`same`] holds for.
fn hashed(state: &RandomState, value: &Value) -> u64 {
    let mut hasher = state.build_hasher();
    match value {
        Value::Null => 0_u8.hash(&mut hasher),
        Value::Bool(truth) => (1_u8, truth).hash(&mut hasher),
        Value::Number(number) => (2_u8, Decimal::of(number)).hash(&mut hasher),
        Value::String(text) => (3_u8, text).hash(&mut hasher),
        Value::Array(items) => {
            4_u8.hash(&mut hasher);
            for item in items {
                hashed(state, item).hash(&mut hasher);
            }
        }
        Value::Object(members) => {
            // Added up, so the members' order does not count.
            let sum = members.iter().fold(0_u64, |sum, (name, value)| {
                sum.wrapping_add(state.hash_one((name, hashed(state, value))))
            });
            (5_u8, sum).hash(&mut hasher);
        }
    }
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_value_is_the_same_however_it_is_written() {
        assert!(same(
            &json!({"a": [1, {"b": 2.0}], "c": null}),
            &json!({"c": null, "a": [1.0, {"b": 2}]})
        ));
        assert!(!same(&json!(0), &json!(false)));
        assert!(!same(&json!([1, 2]), &json!([2, 1])));
        assert!(!same(&json!({"a": 1}), &json!({"b": 1})));
    }

    #[test]
    fn the_first_item_met_twice_is_named() {
        let items = [
            json!({"a": 1, "b": 2}),
            json!("x"),
            json!({"b": 2.0, "a": 1}),
        ];
        assert_eq!(twice(&items), Some((0, 2)));
        assert_eq!(twice(&items[..2]), None);
        let many: Vec<_> = (0..100_000).map(|n| json!(n)).collect();
        assert_eq!(twice(&many), None);
    }
}
