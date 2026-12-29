//! The `format` values this contract asserts: every one JSON Schema
//! 2020-12 defines (Validation, section 7.3).
//!
//! A format is asserted, not annotated: a Location that names one means it.
//! A format no release defines holds, as the specification says an unknown
//! format must, so it is not compiled at all. Dates and times are RFC 3339's,
//! read by the estate's one calendar (`codec::civil`), so the thirty-first of
//! February is no date; a URI is read by `codec::uri`.

mod host;
mod idna;
mod template;

use crate::dialect::Dialect;
use codec::{civil, uri};
use host::Script;

/// A format this contract checks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Format {
    /// RFC 3339 `full-date`.
    Date,
    /// RFC 3339 `full-time`: a time of day and its offset.
    Time,
    /// RFC 3339 `date-time`.
    DateTime,
    /// RFC 3339 appendix A `duration`.
    Duration,
    /// RFC 5321 `Mailbox`.
    Email,
    /// RFC 6531 `Mailbox`: an address in any script.
    IdnEmail,
    /// RFC 1123 `hostname`, an `xn--` label of it one that reads.
    Hostname,
    /// The same until draft-07, which first knew of such labels.
    PlainHostname,
    /// RFC 5890: a hostname in any script.
    IdnHostname,
    Ipv4,
    Ipv6,
    /// RFC 3986.
    Uri,
    UriReference,
    /// RFC 3987.
    Iri,
    IriReference,
    /// RFC 6570.
    UriTemplate,
    /// RFC 6901.
    JsonPointer,
    RelativeJsonPointer,
    Uuid,
    /// ECMA-262.
    Regex,
}

impl Format {
    /// The format `name` names in `dialect`, when it is one this contract
    /// checks.
    #[must_use]
    pub fn named(name: &str, dialect: Dialect) -> Option<Self> {
        Some(match name {
            "date" => Self::Date,
            "time" => Self::Time,
            "date-time" => Self::DateTime,
            "duration" => Self::Duration,
            "email" => Self::Email,
            "idn-email" => Self::IdnEmail,
            "hostname" if dialect < Dialect::Draft7 => Self::PlainHostname,
            "hostname" => Self::Hostname,
            "idn-hostname" => Self::IdnHostname,
            "ipv4" => Self::Ipv4,
            "ipv6" => Self::Ipv6,
            "uri" => Self::Uri,
            "uri-reference" => Self::UriReference,
            "iri" => Self::Iri,
            "iri-reference" => Self::IriReference,
            "uri-template" => Self::UriTemplate,
            "json-pointer" => Self::JsonPointer,
            "relative-json-pointer" => Self::RelativeJsonPointer,
            "uuid" => Self::Uuid,
            "regex" => Self::Regex,
            _ => return None,
        })
    }

    /// Whether `text` is of this format.
    #[must_use]
    pub fn holds(self, text: &str) -> bool {
        match self {
            Self::Date => civil::read_date(text).is_some(),
            Self::Time => is_full_time(text),
            Self::DateTime => {
                civil::read_rfc3339(text).is_some() && text.get(11..).is_some_and(is_full_time)
            }
            Self::Duration => is_duration(text),
            Self::Email => host::is_mailbox(text, false),
            Self::IdnEmail => host::is_mailbox(text, true),
            Self::Hostname => host::is_hostname(text, Script::Coded),
            Self::PlainHostname => host::is_hostname(text, Script::Plain),
            Self::IdnHostname => host::is_hostname(text, Script::Any),
            Self::Ipv4 => text.parse::<std::net::Ipv4Addr>().is_ok(),
            Self::Ipv6 => text.parse::<std::net::Ipv6Addr>().is_ok(),
            Self::Uri => uri::is_uri(text, false),
            Self::UriReference => uri::is_reference(text, false),
            Self::Iri => uri::is_uri(text, true),
            Self::IriReference => uri::is_reference(text, true),
            Self::UriTemplate => template::is_template(text),
            Self::JsonPointer => is_pointer(text),
            Self::RelativeJsonPointer => is_relative_pointer(text),
            Self::Uuid => {
                text.split('-').map(str::len).eq([8, 4, 4, 4, 12])
                    && text.chars().all(|c| c == '-' || c.is_ascii_hexdigit())
            }
            Self::Regex => crate::pattern::is_pattern(text),
        }
    }
}

/// Whether `text` is a time of day and its offset, a leap second only where
/// one falls: at the end of a day in UTC (RFC 3339 section 5.7).
fn is_full_time(text: &str) -> bool {
    let read = civil::read_time(text)
        .and_then(|(time, zone)| civil::read_offset(zone).map(|east| (time, east)));
    read.is_some_and(|(time, east)| {
        let minute = i64::from(time.hour * 60 + time.minute) - east / 60;
        time.second < 60 || minute.rem_euclid(24 * 60) == 24 * 60 - 1
    })
}

/// Whether `text` is a JSON Pointer: nothing, or tokens each after a `/`, a
/// `~` only as `~0` or `~1`.
fn is_pointer(text: &str) -> bool {
    (text.is_empty() || text.starts_with('/'))
        && text
            .split('~')
            .skip(1)
            .all(|after| after.starts_with(['0', '1']))
}

/// Whether `text` is a number of steps up, and a JSON Pointer from there or a
/// `#` for the name there.
fn is_relative_pointer(text: &str) -> bool {
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    let (up, rest) = text.split_at(digits);
    let counts = !up.is_empty() && (up == "0" || !up.starts_with('0'));
    counts && (rest == "#" || is_pointer(rest))
}

/// Whether `text` is an ISO 8601 duration as RFC 3339 appendix A has it:
/// `P1Y2M3DT4H5M6S` with no unit left out between two, or `P4W`.
fn is_duration(text: &str) -> bool {
    let Some(rest) = text.strip_prefix('P') else {
        return false;
    };
    if let Some(weeks) = rest.strip_suffix('W') {
        return !weeks.is_empty() && weeks.bytes().all(|digit| digit.is_ascii_digit());
    }
    let (date, time) = rest
        .split_once('T')
        .map_or((rest, None), |(date, time)| (date, Some(time)));
    let dated = date.is_empty() || are_units(date, "YMD");
    let timed = time.is_none_or(|time| are_units(time, "HMS"));
    dated && timed && !(date.is_empty() && time.is_none())
}

/// Whether `text` is one count or more, each with its unit, the units
/// standing next to each other in `units` and in that order.
fn are_units(text: &str, units: &str) -> bool {
    let mut at = None;
    let mut digits = 0;
    for next in text.chars() {
        if next.is_ascii_digit() {
            digits += 1;
            continue;
        }
        let Some(unit) = units.find(next).filter(|_| digits > 0) else {
            return false;
        };
        if at.is_some_and(|before: usize| before + 1 != unit) {
            return false;
        }
        at = Some(unit);
        digits = 0;
    }
    at.is_some() && digits == 0
}
