//! What a value alone answers: its type, the values allowed, a string's
//! length, pattern and format, a number's limits.

use super::{Here, Issues};
use crate::number::Decimal;
use crate::same::same;
use crate::schema::{Keywords, Limits};
use serde_json::{Number, Value};

pub(super) fn check(keywords: &Keywords, here: Here<'_, '_>, out: &mut Issues) {
    if let Some((allowed, listed)) = &keywords.types
        && !allowed
            .iter()
            .any(|name| has_type(here.value, name, keywords.whole_is_integer))
    {
        let message = format!("is {}, expected {listed}", type_name(here.value));
        out.push(here.issue("type", message));
    }
    if let Some(allowed) = &keywords.enumeration
        && !allowed.iter().any(|value| same(value, here.value))
    {
        out.push(here.issue("enum", "is not one of the allowed values"));
    }
    if let Some(expected) = &keywords.constant
        && !same(expected, here.value)
    {
        out.push(here.issue("const", format!("must be {expected}")));
    }
    match here.value {
        Value::String(text) => string(keywords, text, here, out),
        Value::Number(value) => number(&keywords.number, value, here, out),
        _ => {}
    }
}

fn type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn has_type(value: &Value, wanted: &str, whole_is_integer: bool) -> bool {
    match (wanted, value) {
        ("integer", Value::Number(number)) => {
            number.is_i64() || number.is_u64() || is_whole(number, whole_is_integer)
        }
        (other, value) => type_name(value) == other,
    }
}

/// Whether a number the parser holds as a binary fraction is an integer: one
/// without a fraction, and in draft-04, to which 1.0 is none, one too large to
/// be held as an integer.
fn is_whole(number: &Number, whole_is_integer: bool) -> bool {
    let past = number
        .as_f64()
        .is_some_and(|float| float.abs() >= 2_f64.powi(64));
    (whole_is_integer || past) && Decimal::of(number).is_whole()
}

fn string(keywords: &Keywords, text: &str, here: Here<'_, '_>, out: &mut Issues) {
    if keywords.min_length.is_some() || keywords.max_length.is_some() {
        let length = text.chars().count() as u64;
        if let Some(min) = keywords.min_length
            && length < min
        {
            let message = format!("is {length} characters, at least {min} required");
            out.push(here.issue("minLength", message));
        }
        if let Some(max) = keywords.max_length
            && length > max
        {
            let message = format!("is {length} characters, at most {max} allowed");
            out.push(here.issue("maxLength", message));
        }
    }
    if let Some(pattern) = &keywords.pattern
        && !pattern.is_match(text)
    {
        out.push(here.issue("pattern", "does not match the pattern"));
    }
    if let Some((format, name)) = &keywords.format
        && !format.holds(text)
    {
        out.push(here.issue("format", format!("is not a {name}")));
    }
}

fn number(limits: &Limits, number: &Number, here: Here<'_, '_>, out: &mut Issues) {
    let Limits {
        multiple_of,
        min,
        max,
        above,
        below,
    } = limits;
    if [multiple_of, min, max, above, below]
        .iter()
        .all(|limit| limit.is_none())
    {
        return;
    }
    let value = Decimal::of(number);
    let mut raise = |failed: bool, code: &'static str, what: &str| {
        if failed {
            out.push(here.issue(code, format!("{number} {what}")));
        }
    };
    let over = |limit: &Option<Decimal>| limit.map(|limit| value.cmp(&limit));
    raise(
        over(min).is_some_and(std::cmp::Ordering::is_lt),
        "minimum",
        "is below the minimum",
    );
    raise(
        over(max).is_some_and(std::cmp::Ordering::is_gt),
        "maximum",
        "is above the maximum",
    );
    raise(
        over(above).is_some_and(std::cmp::Ordering::is_le),
        "exclusiveMinimum",
        "is not above the minimum",
    );
    raise(
        over(below).is_some_and(std::cmp::Ordering::is_ge),
        "exclusiveMaximum",
        "is not below the maximum",
    );
    raise(
        multiple_of.is_some_and(|divisor| !value.is_multiple_of(divisor)),
        "multipleOf",
        "is not a multiple of the number required",
    );
}
