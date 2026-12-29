//! A URI Template (RFC 6570), its form.

/// Whether `text` is a URI Template: literals, and expressions in braces.
pub(super) fn is_template(text: &str) -> bool {
    let mut rest = text;
    while let Some(at) = rest.find(['{', '}']) {
        let (literal, from) = rest.split_at(at);
        let Some((expression, after)) = from
            .strip_prefix('{')
            .and_then(|within| within.split_once('}'))
        else {
            return false;
        };
        if !(is_literal(literal) && is_expression(expression)) {
            return false;
        }
        rest = after;
    }
    is_literal(rest)
}

/// Characters no literal holds (section 2.1), and a `%` only of a byte.
fn is_literal(text: &str) -> bool {
    let bytes = text.as_bytes();
    text.char_indices().all(|(at, next)| match next {
        '%' => bytes
            .get(at + 1..at + 3)
            .is_some_and(|byte| byte.iter().all(u8::is_ascii_hexdigit)),
        '"' | '<' | '>' | '\\' | '^' | '`' | '|' | ' ' => false,
        _ => !next.is_control(),
    })
}

/// An operator, and variables parted by commas, each with a prefix's length
/// or a `*` at most (section 2.2 to 2.4).
fn is_expression(text: &str) -> bool {
    let variables = text.strip_prefix(['+', '#', '.', '/', ';', '?', '&', '=', ',', '!', '@', '|']);
    variables.unwrap_or(text).split(',').all(|variable| {
        let name = match variable.split_once(':') {
            Some((name, length)) => {
                let counts = matches!(length.len(), 1..=4)
                    && !length.starts_with('0')
                    && length.bytes().all(|digit| digit.is_ascii_digit());
                if !counts {
                    return false;
                }
                name
            }
            None => variable.strip_suffix('*').unwrap_or(variable),
        };
        name.split('.').all(|part| {
            !part.is_empty()
                && is_literal(part)
                && part
                    .chars()
                    .all(|next| next.is_ascii_alphanumeric() || matches!(next, '_' | '%'))
        })
    })
}
