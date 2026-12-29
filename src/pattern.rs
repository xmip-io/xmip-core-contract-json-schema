//! `pattern` and `patternProperties`: an ECMA-262 regular expression, as JSON
//! Schema has them, written for the estate's engine, whose automata read a
//! text once whatever the pattern, so no Stream can stall a Location.
//!
//! The two languages differ where the same letters mean other things: `\d`,
//! `\w` and `\b` are ASCII in ECMA-262, `.` stops at four line ends, `[` is
//! itself inside a class. Those are translated. What an automaton cannot do, a
//! look-ahead, a look-behind and a back-reference, is refused by name when the
//! schema is bound.

use regex::Regex;
use std::fmt;
use std::iter::Peekable;
use std::str::Chars;

const DIGIT: &str = "0-9";
const WORD: &str = "0-9A-Za-z_";
const SPACE: &str = r"\t\n\x0B\x0C\r\x{FEFF}\p{Zs}\x{2028}\x{2029}";
const LINE_END: &str = r"\n\r\x{2028}\x{2029}";

/// `pattern` compiled, or why it is not, in words that follow its text.
pub(crate) fn compiled(pattern: &str) -> Result<Regex, String> {
    let (written, beyond) = translated(pattern)?;
    if let Some(beyond) = beyond {
        return Err(format!(
            "asks for {beyond}, which an engine that reads a text once has not"
        ));
    }
    Regex::new(&written).map_err(|refused| {
        let said = refused.to_string();
        let last = said.lines().last().unwrap_or_default();
        format!("is not a pattern: {}", last.trim_start_matches("error: "))
    })
}

/// Whether `text` is an ECMA-262 regular expression, one this engine cannot
/// run included.
pub(crate) fn is_pattern(text: &str) -> bool {
    translated(text).is_ok_and(|(written, _)| Regex::new(&written).is_ok())
}

/// `pattern` as the engine writes it, and what it asks for that the engine
/// has not; an error where it is no ECMA-262 pattern.
fn translated(pattern: &str) -> Result<(String, Option<&'static str>), String> {
    let mut translation = Translation {
        left: pattern.chars().peekable(),
        written: String::with_capacity(pattern.len()),
        beyond: None,
    };
    while let Some(next) = translation.left.next() {
        translation.one(next)?;
    }
    Ok((translation.written, translation.beyond))
}

struct Translation<'a> {
    left: Peekable<Chars<'a>>,
    written: String,
    beyond: Option<&'static str>,
}

impl Translation<'_> {
    /// One character outside a class.
    fn one(&mut self, next: char) -> Result<(), String> {
        match next {
            '\\' => self.escape(false)?,
            '[' => self.class()?,
            '(' => self.group()?,
            '.' => self.write(format_args!("[^{LINE_END}]")),
            '{' if !self.counts() => self.written.push_str(r"\{"),
            '}' | ']' => {
                self.written.push('\\');
                self.written.push(next);
            }
            // A count is copied whole, so its brace is not taken for one alone.
            '{' => {
                self.written.push(next);
                for next in self.left.by_ref() {
                    self.written.push(next);
                    if next == '}' {
                        break;
                    }
                }
            }
            _ => self.written.push(next),
        }
        Ok(())
    }

    /// Whether what follows a `{` is a count, `2}`, `2,}` or `2,4}`.
    fn counts(&self) -> bool {
        let count: String = self.left.clone().take_while(|&next| next != '}').collect();
        let closed = self.left.clone().any(|next| next == '}');
        let (least, most) = count.split_once(',').unwrap_or((&count, ""));
        let digits = |text: &str| text.bytes().all(|digit| digit.is_ascii_digit());
        closed && !least.is_empty() && digits(least) && digits(most)
    }

    /// What follows a `(`: a group, named or not, or a look around.
    fn group(&mut self) -> Result<(), String> {
        self.written.push('(');
        if self.left.next_if_eq(&'?').is_none() {
            return Ok(());
        }
        self.written.push('?');
        let mut ahead = self.left.clone();
        let look = match (ahead.next(), ahead.next()) {
            (Some('=' | '!'), _) => Some((1, "a look-ahead")),
            (Some('<'), Some('=' | '!')) => Some((2, "a look-behind")),
            _ => None,
        };
        if let Some((length, look)) = look {
            for _ in 0..length {
                self.left.next();
            }
            self.written.push(':');
            self.beyond = Some(look);
            return Ok(());
        }
        // `(?<name>` and `(?:`, and ECMA-262's `(?i:`, never `(?i)` or `(?P`.
        if self.left.peek() == Some(&'<') {
            return Ok(());
        }
        while let Some(&next) = self.left.peek() {
            if next == ':' {
                return Ok(());
            }
            if !"ims-".contains(next) {
                break;
            }
            self.written.push(next);
            self.left.next();
        }
        Err("is not a pattern: ECMA-262 has no such group".to_string())
    }

    /// What follows a `[`, to the `]` that ends it.
    fn class(&mut self) -> Result<(), String> {
        let not = self.left.next_if_eq(&'^').is_some();
        if self.left.next_if_eq(&']').is_some() {
            // Nothing, or anything at all.
            self.written
                .push_str(if not { r"[\s\S]" } else { r"[^\s\S]" });
            return Ok(());
        }
        self.written.push_str(if not { "[^" } else { "[" });
        while let Some(next) = self.left.next() {
            match next {
                ']' => {
                    self.written.push(']');
                    return Ok(());
                }
                '\\' => self.escape(true)?,
                // The engine's own sets within a class, `[a&&b]`, are not ECMA's.
                '[' | '&' | '~' => {
                    self.written.push('\\');
                    self.written.push(next);
                }
                '-' if self.left.peek() == Some(&'-') => self.written.push_str(r"\-"),
                _ => self.written.push(next),
            }
        }
        Err("is not a pattern: a class is not closed".to_string())
    }

    /// What follows a `\`, inside a class or outside one.
    fn escape(&mut self, class: bool) -> Result<(), String> {
        let Some(next) = self.left.next() else {
            return Err("is not a pattern: it ends in an escape".to_string());
        };
        match next {
            'd' => self.set("", DIGIT),
            'D' => self.set("^", DIGIT),
            'w' => self.set("", WORD),
            'W' => self.set("^", WORD),
            's' => self.set("", SPACE),
            'S' => self.set("^", SPACE),
            'b' if class => self.written.push_str(r"\x08"),
            'b' => self.written.push_str(r"(?-u:\b)"),
            'B' if !class => self.written.push_str(r"\B"),
            't' | 'n' | 'r' | 'f' | 'v' | 'p' | 'P' => {
                self.written.push('\\');
                self.written.push(next);
                if matches!(next, 'p' | 'P') {
                    self.property()?;
                }
            }
            '0' => self.written.push_str(r"\x00"),
            'c' => match self.left.next() {
                Some(letter) if letter.is_ascii_alphabetic() => {
                    let control = u32::from(letter) % 32;
                    self.write(format_args!("\\x{{{control:X}}}"));
                }
                _ => return Err("is not a pattern: \\c names no control letter".to_string()),
            },
            'x' => self.code(2)?,
            'u' => self.code(4)?,
            '1'..='9' if !class => self.beyond = Some("a back-reference"),
            'k' if !class && self.left.next_if_eq(&'<').is_some() => {
                self.left.by_ref().find(|&next| next == '>');
                self.beyond = Some("a back-reference");
            }
            _ if next.is_ascii_alphanumeric() => {
                return Err(format!("is not a pattern: ECMA-262 has no escape \\{next}"));
            }
            _ => self
                .written
                .push_str(&regex::escape(next.encode_utf8(&mut [0; 4]))),
        }
        Ok(())
    }

    fn write(&mut self, text: fmt::Arguments<'_>) {
        self.written.push_str(&fmt::format(text));
    }

    /// A class of `characters`, or of all others: one inside another is their
    /// union, so it stands inside a class as outside one.
    fn set(&mut self, not: &str, characters: &str) {
        self.write(format_args!("[{not}{characters}]"));
    }

    /// The braces after `\p`.
    fn property(&mut self) -> Result<(), String> {
        if self.left.peek() != Some(&'{') {
            return Err("is not a pattern: \\p names no property".to_string());
        }
        for next in self.left.by_ref() {
            self.written.push(next);
            if next == '}' {
                break;
            }
        }
        Ok(())
    }

    /// The character a code of `digits` hexadecimal digits names, or one in
    /// braces; two that are a surrogate pair name one.
    fn code(&mut self, digits: usize) -> Result<(), String> {
        let wrong = || "is not a pattern: a character's code is not hexadecimal".to_string();
        let read = |text: &str| u32::from_str_radix(text, 16).map_err(|_not| wrong());
        let mut code = if digits == 4 && self.left.next_if_eq(&'{').is_some() {
            let braced: String = self.left.by_ref().take_while(|&next| next != '}').collect();
            read(&braced)?
        } else {
            read(&self.left.by_ref().take(digits).collect::<String>())?
        };
        if (0xD800..0xDC00).contains(&code) {
            let mut ahead = self.left.clone();
            let pair = ahead.next() == Some('\\') && ahead.next() == Some('u');
            let low: String = ahead.by_ref().take(4).collect();
            match u32::from_str_radix(&low, 16) {
                Ok(low) if pair && (0xDC00..0xE000).contains(&low) => {
                    code = 0x1_0000 + ((code - 0xD800) << 10) + (low - 0xDC00);
                    self.left = ahead;
                }
                _ => return Err(wrong()),
            }
        }
        self.write(format_args!("\\x{{{code:X}}}"));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches(pattern: &str, text: &str) -> bool {
        compiled(pattern)
            .expect("the test's pattern should compile")
            .is_match(text)
    }

    #[test]
    fn a_pattern_means_what_ecma_262_says() {
        assert!(matches(r"^\d+$", "42"));
        assert!(!matches(r"^\d$", "\u{9ea}"), "a Bengali digit is no \\d");
        assert!(!matches(r"^\w$", "é"));
        assert!(matches(r"^\W$", "é"));
        assert!(matches(r"^\s$", "\u{feff}"));
        assert!(!matches("^.$", "\u{2028}"));
        assert!(matches(r"^\cC$", "\u{3}"));
        assert!(matches(r"^[\w.-]+@[^\s@]+$", "a.b-c@example.test"));
        assert!(matches(r"^[[&&~a--]+$", "[&~a-"));
        assert!(matches(r"^\u{1F432}\uD83D\uDC32*$", "🐲🐲"));
        assert!(matches("^{.*}$", "{x}"));
        assert!(matches(r"^a{2,3}\/$", "aaa/"));
        assert!(!matches("[]", "x"));
        assert!(matches("[^]", "\n"));
    }

    #[test]
    fn what_no_automaton_does_is_named_and_what_is_no_pattern_is_not_one() {
        for (pattern, asked) in [
            ("^(?!x)", "look-ahead"),
            ("(?<=a)b", "look-behind"),
            (r"(a)\1", "back-reference"),
            (r"(?<n>a)\k<n>", "back-reference"),
        ] {
            let refused = compiled(pattern).expect_err("it should be refused");
            assert!(refused.contains(asked), "{pattern}: {refused}");
            assert!(is_pattern(pattern), "{pattern}");
        }
        for none in ["(", r"\a", "(?i)a", "(?P<n>a)", "(?#x)", "[a", "a\\"] {
            assert!(compiled(none).is_err(), "{none}");
            assert!(!is_pattern(none), "{none}");
        }
    }
}
