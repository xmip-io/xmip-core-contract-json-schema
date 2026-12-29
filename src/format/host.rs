//! A host's name and a mailbox, in ASCII or in any script.

use super::idna;
use std::net::{Ipv4Addr, Ipv6Addr};

/// The longest a name is, and a label of it (RFC 1035 section 2.3.4).
const NAME: usize = 253;
const LABEL: usize = 63;

/// What a name's labels are held to besides RFC 1123.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Script {
    /// Nothing, as until draft-07: `--` third and fourth is a letter's place.
    Plain,
    /// An `xn--` label must read (RFC 5891 section 4.2.3.1).
    Coded,
    /// Labels may be in any script (RFC 5890).
    Any,
}

/// Whether `text` is a hostname (RFC 1123 section 2.1).
pub(super) fn is_hostname(text: &str, script: Script) -> bool {
    let text = match script {
        Script::Any => idna::mapped(text),
        _ => text.to_string(),
    };
    if text.is_empty() || text.chars().count() > NAME {
        return false;
    }
    let mut read = Vec::new();
    for label in text.split('.') {
        let plain = !label.is_empty()
            && label.len() <= LABEL
            && label
                .bytes()
                .all(|next| next.is_ascii_alphanumeric() || next == b'-');
        if label.starts_with('-') || label.ends_with('-') || !(plain || script == Script::Any) {
            return false;
        }
        if plain && (script == Script::Plain || label.get(2..4) != Some("--")) {
            read.push(label.to_string());
            continue;
        }
        let own = if plain {
            idna::read(label)
        } else {
            (!label.is_ascii()).then(|| label.to_string())
        };
        match own.filter(|own| idna::is_label(own)) {
            Some(own) => read.push(own),
            None => return false,
        }
    }
    script == Script::Plain || idna::run_one_way(&read)
}

/// Whether `text` is a mailbox (RFC 5321 section 4.1.2), or, with
/// `international`, one in any script (RFC 6531).
pub(super) fn is_mailbox(text: &str, international: bool) -> bool {
    let Some((local, domain)) = text.rsplit_once('@') else {
        return false;
    };
    let may = |next: char| international && !next.is_ascii();
    let atom = |atom: &str| {
        !atom.is_empty()
            && atom.chars().all(|next| {
                next.is_ascii_alphanumeric() || "!#$%&'*+-/=?^_`{|}~".contains(next) || may(next)
            })
    };
    let quoted = || {
        let Some(within) = local
            .strip_prefix('"')
            .and_then(|rest| rest.strip_suffix('"'))
        else {
            return false;
        };
        let mut left = within.chars();
        while let Some(next) = left.next() {
            let plain = (' '..='~').contains(&next) && next != '"';
            let held = if next == '\\' {
                left.next().is_some_and(|next| (' '..='~').contains(&next))
            } else {
                plain || may(next)
            };
            if !held {
                return false;
            }
        }
        true
    };
    // 64 octets before the `@` (section 4.5.3.1.1).
    local.len() <= 64
        && (local.split('.').all(atom) || quoted())
        && match domain
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            Some(address) => match address.split_at_checked(5) {
                Some((tag, address)) if tag.eq_ignore_ascii_case("IPv6:") => {
                    address.parse::<Ipv6Addr>().is_ok()
                }
                _ => address.parse::<Ipv4Addr>().is_ok(),
            },
            None => is_hostname(
                domain,
                if international {
                    Script::Any
                } else {
                    Script::Coded
                },
            ),
        }
}
