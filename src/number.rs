//! A JSON number as a decimal, exactly: what `minimum`, `multipleOf`, `enum`
//! and `uniqueItems` compare. A binary fraction cannot say 0.01 and rounds an
//! integer past 2^53, so 19.99 would be no multiple of 0.01, and two numbers
//! apart would be one.

use serde_json::Number;
use std::cmp::Ordering;

/// `digits` times ten to the `exponent`, the last digit never a zero, so a
/// number is written one way: 1, 1.0 and 1e0 are the same.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct Decimal {
    negative: bool,
    digits: u64,
    exponent: i32,
}

impl Decimal {
    /// The decimal `number` is, as the JSON parser holds it: an integer of 64
    /// bits as it is, any other by the shortest decimal that reads back as
    /// the same number, which is the one that was written wherever it had at
    /// most 15 digits.
    pub(crate) fn of(number: &Number) -> Self {
        if let Some(whole) = number.as_u64() {
            return Self::normal(false, whole, 0);
        }
        if let Some(whole) = number.as_i64() {
            return Self::normal(true, whole.unsigned_abs(), 0);
        }
        let float = number.as_f64().unwrap_or_default();
        // `-1.25e-7`: at most 17 digits.
        let written = format!("{:e}", float.abs());
        let (mantissa, exponent) = written.split_once('e').unwrap_or((&written, "0"));
        let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
        let digits = format!("{whole}{fraction}").parse().unwrap_or(0);
        let exponent: i32 = exponent.parse().unwrap_or(0);
        let places = i32::try_from(fraction.len()).unwrap_or(0);
        Self::normal(
            float.is_sign_negative(),
            digits,
            exponent.saturating_sub(places),
        )
    }

    fn normal(negative: bool, mut digits: u64, mut exponent: i32) -> Self {
        if digits == 0 {
            return Self {
                negative: false,
                digits: 0,
                exponent: 0,
            };
        }
        while digits.is_multiple_of(10) {
            digits /= 10;
            exponent = exponent.saturating_add(1);
        }
        Self {
            negative,
            digits,
            exponent,
        }
    }

    /// Whether it has no fraction.
    pub(crate) const fn is_whole(self) -> bool {
        self.exponent >= 0
    }

    /// Whether it is a whole number of times `divisor`, which is above zero.
    pub(crate) fn is_multiple_of(self, divisor: Self) -> bool {
        if self.digits == 0 {
            return true;
        }
        if divisor.digits == 0 {
            return false;
        }
        let shift = self.exponent.saturating_sub(divisor.exponent);
        let by = u128::from(divisor.digits);
        if shift >= 0 {
            // The remainder of digits * 10^shift, taken as it grows: both
            // stay under 2^64, so their product never overflows.
            let mut left = u128::from(self.digits) % by;
            for _ in 0..shift {
                if left == 0 {
                    break;
                }
                left = left * 10 % by;
            }
            return left == 0;
        }
        10_u128
            .checked_pow(shift.unsigned_abs())
            .and_then(|scale| scale.checked_mul(by))
            .is_some_and(|by| u128::from(self.digits).is_multiple_of(by))
    }

    /// Its size without the sign, against `other`'s.
    fn magnitude(self, other: Self) -> Ordering {
        let length = |digits: u64| i32::try_from(digits.checked_ilog10().unwrap_or(0)).unwrap_or(0);
        let place = |of: Self| of.exponent.saturating_add(length(of.digits));
        place(self).cmp(&place(other)).then_with(|| {
            // The same first place: aligned, neither is over 20 digits.
            let low = self.exponent.min(other.exponent);
            let aligned = |of: Self| {
                let by = of.exponent.saturating_sub(low).unsigned_abs();
                u128::from(of.digits).saturating_mul(10_u128.saturating_pow(by))
            };
            aligned(self).cmp(&aligned(other))
        })
    }
}

impl PartialOrd for Decimal {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Decimal {
    fn cmp(&self, other: &Self) -> Ordering {
        let sign = |of: &Self| match (of.digits, of.negative) {
            (0, _) => 0,
            (_, true) => -1,
            (_, false) => 1,
        };
        sign(self).cmp(&sign(other)).then_with(|| {
            if self.digits == 0 {
                Ordering::Equal
            } else if self.negative {
                other.magnitude(*self)
            } else {
                self.magnitude(*other)
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decimal(text: &str) -> Decimal {
        Decimal::of(&serde_json::from_str(text).expect("the test's number should be JSON"))
    }

    #[test]
    fn a_number_is_one_decimal_however_it_is_written() {
        for (one, same) in [
            ("1", "1.0"),
            ("100", "1e2"),
            ("0", "-0.0"),
            ("0.10", "1e-1"),
        ] {
            assert_eq!(decimal(one), decimal(same), "{one} {same}");
        }
        assert!(decimal("2.0").is_whole());
        assert!(!decimal("2.5").is_whole());
    }

    #[test]
    fn numbers_are_ordered_exactly() {
        let ordered = [
            "-1e300",
            "-9007199254740993",
            "-9007199254740992",
            "-0.5",
            "0",
            "1e-300",
            "0.5",
            "1",
            "9007199254740992",
            "9007199254740993",
            "18446744073709551615",
            "1e300",
        ];
        for pair in ordered.windows(2) {
            assert!(decimal(pair[0]) < decimal(pair[1]), "{pair:?}");
            assert!(decimal(pair[1]) > decimal(pair[0]), "{pair:?}");
        }
    }

    #[test]
    fn a_multiple_is_exact() {
        for (number, divisor) in [
            ("19.99", "0.01"),
            ("0.0075", "0.0001"),
            ("1e308", "0.5"),
            ("0", "3"),
            ("-6", "2"),
            ("12391239123", "1e-8"),
        ] {
            assert!(
                decimal(number).is_multiple_of(decimal(divisor)),
                "{number} {divisor}"
            );
        }
        for (number, divisor) in [
            ("0.00751", "0.0001"),
            ("7", "2"),
            ("1", "1e300"),
            ("35", "1.5"),
        ] {
            assert!(
                !decimal(number).is_multiple_of(decimal(divisor)),
                "{number} {divisor}"
            );
        }
    }
}
