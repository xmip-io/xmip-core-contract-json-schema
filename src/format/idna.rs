//! Labels in any script (RFC 5890 to 5893): Punycode both ways, the rules a
//! character's neighbors answer, and the rule for text that runs right to
//! left. The table of every character Unicode disallows is not kept: a
//! letter, a digit or a mark of any script is allowed.

/// The longest a label is, as it goes on the wire (RFC 1035 section 2.3.4).
const LABEL: usize = 63;

/// `text` as a reader maps it before it is looked at (UTS 46): what shows
/// nothing left out, the East Asian widths and full stops as their own.
pub(super) fn mapped(text: &str) -> String {
    text.chars()
        .filter(|next| !matches!(next, '\u{ad}' | '\u{200b}' | '\u{2060}' | '\u{feff}'))
        .map(|next| match next {
            '\u{3002}' | '\u{ff61}' => '.',
            '\u{ff01}'..='\u{ff5e}' => char::from_u32(u32::from(next) - 0xFEE0).unwrap_or(next),
            _ => next,
        })
        .collect()
}

/// The label an `xn--` one stands for, when it is the one way to write it.
pub(super) fn read(label: &str) -> Option<String> {
    let coded = label
        .get(..4)
        .filter(|prefix| prefix.eq_ignore_ascii_case("xn--"))
        .and_then(|_| label.get(4..))?;
    let read = decoded(coded)?;
    let same = encoded(&read)?.eq_ignore_ascii_case(coded);
    (!read.is_ascii() && same).then_some(read)
}

/// Whether `label` may stand as one in its own script: RFC 5891 section
/// 4.2, and RFC 5892 appendix A.
pub(super) fn is_label(label: &str) -> bool {
    let all: Vec<char> = label.chars().collect();
    let at = |index: Option<usize>| index.and_then(|index| all.get(index)).copied();
    if all.get(2..4) == Some(&['-', '-'])
        || all.first().is_some_and(|&first| is_mark(first))
        || encoded(label).is_none_or(|coded| coded.len() + 4 > LABEL)
    {
        return false;
    }
    all.iter().enumerate().all(|(index, &next)| {
        let before = at(index.checked_sub(1));
        let after = at(index.checked_add(1));
        match next {
            // MIDDLE DOT, between two l.
            '\u{b7}' => before == Some('l') && after == Some('l'),
            // GREEK LOWER NUMERAL SIGN, before a Greek letter.
            '\u{375}' => after.is_some_and(|next| ('\u{370}'..='\u{3ff}').contains(&next)),
            // HEBREW PUNCTUATION GERESH and GERSHAYIM, after a Hebrew one.
            '\u{5f3}' | '\u{5f4}' => {
                before.is_some_and(|next| ('\u{590}'..='\u{5ff}').contains(&next))
            }
            // KATAKANA MIDDLE DOT, beside Japanese.
            '\u{30fb}' => all.iter().any(|&next| is_japanese(next)),
            // ZERO WIDTH NON-JOINER, after a virama or between two that join.
            '\u{200c}' => {
                before.is_some_and(is_virama)
                    || (before.is_some_and(joins_after) && after.is_some_and(is_arabic_letter))
            }
            // ZERO WIDTH JOINER, after a virama.
            '\u{200d}' => before.is_some_and(is_virama),
            // Allowed and disallowed by name (RFC 5892 section 2.6).
            '\u{6fd}' | '\u{6fe}' | '\u{f0b}' | '-' => true,
            '\u{302e}' | '\u{302f}' | '\u{640}' | '\u{7fa}' => false,
            _ => {
                next.is_ascii_alphanumeric()
                    || (!next.is_ascii() && (next.is_alphanumeric() || is_mark(next)))
            }
        }
    })
}

/// Which way a character runs (RFC 5893 section 2).
#[derive(Clone, Copy, PartialEq)]
enum Runs {
    Left,
    Right,
    Digit,
    ArabicDigit,
    Mark,
    Neither,
}

const fn runs(next: char) -> Runs {
    match next {
        '0'..='9' | '\u{6f0}'..='\u{6f9}' => Runs::Digit,
        '\u{660}'..='\u{669}' => Runs::ArabicDigit,
        '-' | '\u{b7}' | '\u{30fb}' | '\u{200c}' | '\u{200d}' => Runs::Neither,
        _ if is_mark(next) => Runs::Mark,
        '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}' => Runs::Right,
        _ => Runs::Left,
    }
}

/// Whether the labels of a name keep to the Bidi rule: asked of a name one
/// label of which runs right to left.
pub(super) fn run_one_way(labels: &[String]) -> bool {
    let right = |label: &String| {
        label
            .chars()
            .any(|next| matches!(runs(next), Runs::Right | Runs::ArabicDigit))
    };
    if !labels.iter().any(right) {
        return true;
    }
    labels.iter().all(|label| {
        let has = |way: Runs| label.chars().any(|next| runs(next) == way);
        let last = label.chars().map(runs).rfind(|&way| way != Runs::Mark);
        match label.chars().next().map(runs) {
            Some(Runs::Right) => {
                !(has(Runs::Left) || has(Runs::Digit) && has(Runs::ArabicDigit))
                    && last != Some(Runs::Neither)
            }
            Some(Runs::Left) => {
                !has(Runs::Right)
                    && !has(Runs::ArabicDigit)
                    && matches!(last, Some(Runs::Left | Runs::Digit))
            }
            _ => false,
        }
    })
}

fn is_japanese(next: char) -> bool {
    matches!(next, '\u{3041}'..='\u{309f}' | '\u{30a0}'..='\u{30fa}' | '\u{30fc}'..='\u{30ff}'
        | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{3005}' | '\u{3007}')
}

/// Whether `next` is a mark that joins to the one before it.
const fn is_mark(next: char) -> bool {
    matches!(next, '\u{300}'..='\u{36f}' | '\u{483}'..='\u{487}' | '\u{591}'..='\u{5bd}'
        | '\u{610}'..='\u{61a}' | '\u{64b}'..='\u{65f}' | '\u{302a}'..='\u{302f}'
        | '\u{3099}' | '\u{309a}' | '\u{20d0}'..='\u{20f0}' | '\u{fe20}'..='\u{fe2f}'
        | '\u{900}'..='\u{903}' | '\u{93a}'..='\u{93c}' | '\u{93e}'..='\u{94f}'
        | '\u{981}'..='\u{983}' | '\u{9be}'..='\u{9cd}')
}

const fn is_virama(next: char) -> bool {
    matches!(
        next,
        '\u{94d}'
            | '\u{9cd}'
            | '\u{a4d}'
            | '\u{acd}'
            | '\u{b4d}'
            | '\u{bcd}'
            | '\u{c4d}'
            | '\u{ccd}'
            | '\u{d4d}'
            | '\u{dca}'
    )
}

const fn is_arabic_letter(next: char) -> bool {
    matches!(next, '\u{620}'..='\u{63f}' | '\u{641}'..='\u{64a}' | '\u{66e}'..='\u{6d3}')
}

/// Whether an Arabic letter joins to the one after it.
const fn joins_after(next: char) -> bool {
    is_arabic_letter(next)
        && !matches!(next, '\u{621}'..='\u{625}' | '\u{627}' | '\u{629}' | '\u{62f}'..='\u{632}'
            | '\u{648}' | '\u{671}'..='\u{677}' | '\u{688}'..='\u{699}' | '\u{6c0}'
            | '\u{6c3}'..='\u{6cb}' | '\u{6cd}' | '\u{6cf}' | '\u{6d2}' | '\u{6d3}')
}

/// The next bias (RFC 3492 section 6.1).
fn adapted(delta: u32, count: u32, first: bool) -> u32 {
    let mut delta = delta / if first { 700 } else { 2 };
    delta += delta / count;
    let mut bias = 0;
    while delta > 455 {
        delta /= 35;
        bias += 36;
    }
    bias + 36 * delta / (delta + 38)
}

/// The characters a Punycode text stands for (RFC 3492 section 6.2).
fn decoded(text: &str) -> Option<String> {
    let (basic, coded) = text.rsplit_once('-').unwrap_or(("", text));
    let mut read: Vec<char> = basic.chars().collect();
    let (mut code, mut at, mut bias) = (128_u32, 0_u32, 72_u32);
    let mut left = coded.bytes().peekable();
    while left.peek().is_some() {
        let (before, mut weight, mut step) = (at, 1_u32, 36_u32);
        loop {
            let digit = match left.next()? {
                letter @ b'a'..=b'z' => letter - b'a',
                letter @ b'A'..=b'Z' => letter - b'A',
                number @ b'0'..=b'9' => number - b'0' + 26,
                _ => return None,
            };
            let digit = u32::from(digit);
            at = at.checked_add(digit.checked_mul(weight)?)?;
            let least = step.saturating_sub(bias).clamp(1, 26);
            if digit < least {
                break;
            }
            weight = weight.checked_mul(36 - least)?;
            step += 36;
        }
        let count = u32::try_from(read.len()).ok()?.checked_add(1)?;
        bias = adapted(at - before, count, before == 0);
        code = code.checked_add(at / count)?;
        at %= count;
        read.insert(usize::try_from(at).ok()?, char::from_u32(code)?);
        at += 1;
    }
    Some(read.into_iter().collect())
}

/// `label` as Punycode writes it (RFC 3492 section 6.3).
fn encoded(label: &str) -> Option<String> {
    let mut written: String = label.chars().filter(char::is_ascii).collect();
    let basic = u32::try_from(written.len()).ok()?;
    if basic > 0 {
        written.push('-');
    }
    let total = u32::try_from(label.chars().count()).ok()?;
    let (mut done, mut code, mut delta, mut bias) = (basic, 128_u32, 0_u32, 72_u32);
    while done < total {
        let next = label.chars().map(u32::from).filter(|&c| c >= code).min()?;
        delta = delta.checked_add((next - code).checked_mul(done + 1)?)?;
        code = next;
        for character in label.chars().map(u32::from) {
            if character < code {
                delta = delta.checked_add(1)?;
            }
            if character != code {
                continue;
            }
            let (mut left, mut step) = (delta, 36_u32);
            loop {
                let least = step.saturating_sub(bias).clamp(1, 26);
                if left < least {
                    break;
                }
                written.push(digit(least + (left - least) % (36 - least))?);
                left = (left - least) / (36 - least);
                step += 36;
            }
            written.push(digit(left)?);
            bias = adapted(delta, done + 1, done == basic);
            delta = 0;
            done += 1;
        }
        delta = delta.checked_add(1)?;
        code = code.checked_add(1)?;
    }
    Some(written)
}

/// Punycode's digit of a value under 36.
fn digit(value: u32) -> Option<char> {
    char::from_digit((value + 10) % 36, 36)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_label_is_written_in_punycode_and_read_back() {
        for (label, coded) in [
            ("bücher", "bcher-kva"),
            ("中国", "fiqs8s"),
            ("実例", "fsq470a"),
            ("ไทย", "o3cw4h"),
        ] {
            assert_eq!(encoded(label).as_deref(), Some(coded));
            assert_eq!(decoded(coded).as_deref(), Some(label));
            assert_eq!(read(&format!("XN--{coded}")).as_deref(), Some(label));
        }
        assert_eq!(read("xn--X"), None);
    }
}
