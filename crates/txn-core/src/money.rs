//! Exact monetary amounts stored as whole cents.

use std::fmt;
use std::iter::Sum;
use std::ops::{Add, AddAssign, Neg, Sub, SubAssign};
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// Largest absolute amount accepted by [`Money::parse`]: one trillion dollars.
const MAX_ABS_CENTS: i64 = 100_000_000_000_000;

/// A dollar amount held as an exact number of cents.
///
/// Amounts are always rounded to two decimal places when parsed from user
/// input, so arithmetic never accumulates floating point error.
///
/// # Examples
///
/// ```
/// use txn_core::Money;
///
/// let amount = Money::parse("$1,234.567").unwrap();
/// assert_eq!(amount.cents(), 123_457);
/// assert_eq!(amount.to_string(), "$1,234.57");
/// ```
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Money(i64);

/// Error returned when user input cannot be read as a dollar amount.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ParseMoneyError {
    /// The input was empty or only whitespace / currency symbols.
    #[error("amount is empty")]
    Empty,
    /// The input contained characters that are not part of a number.
    #[error("`{0}` is not a valid amount")]
    Invalid(String),
    /// The amount is larger than the supported range.
    #[error("amount is too large")]
    OutOfRange,
}

impl Money {
    /// Zero dollars.
    pub const ZERO: Self = Self(0);

    /// Creates an amount from a whole number of cents.
    #[must_use]
    pub const fn from_cents(cents: i64) -> Self {
        Self(cents)
    }

    /// Returns the amount as a whole number of cents.
    #[must_use]
    pub const fn cents(self) -> i64 {
        self.0
    }

    /// Returns `true` when the amount is greater than zero.
    #[must_use]
    pub const fn is_positive(self) -> bool {
        self.0 > 0
    }

    /// Returns `true` when the amount is less than zero.
    #[must_use]
    pub const fn is_negative(self) -> bool {
        self.0 < 0
    }

    /// Parses user input such as `"12.5"`, `"$1,200"` or `"-3.999"`,
    /// rounding half away from zero to two decimal places.
    ///
    /// Leading/trailing whitespace, a `$` sign and thousands separators are
    /// ignored. A minus sign may appear before or after the `$`.
    ///
    /// # Errors
    ///
    /// - [`ParseMoneyError::Empty`] when there are no digits.
    /// - [`ParseMoneyError::Invalid`] when the text is not a decimal number.
    /// - [`ParseMoneyError::OutOfRange`] above one trillion dollars.
    pub fn parse(input: &str) -> Result<Self, ParseMoneyError> {
        let invalid = || ParseMoneyError::Invalid(input.trim().to_owned());

        let mut text: String = input
            .chars()
            .filter(|c| !c.is_whitespace() && *c != ',')
            .collect();
        let negative = strip_sign(&mut text);
        if let Some(rest) = text.strip_prefix('$') {
            text = rest.to_owned();
        }
        let negative = negative ^ strip_sign(&mut text);
        if text.is_empty() {
            return Err(ParseMoneyError::Empty);
        }

        let (whole, fraction) = text.split_once('.').unwrap_or((&text, ""));
        let all_digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
        if !all_digits(whole) || !all_digits(fraction) || (whole.is_empty() && fraction.is_empty())
        {
            return Err(invalid());
        }

        let dollars: i64 = if whole.is_empty() {
            0
        } else {
            whole.parse().map_err(|_| ParseMoneyError::OutOfRange)?
        };
        let mut digits = fraction.bytes().map(|b| i64::from(b - b'0'));
        let tenths = digits.next().unwrap_or(0);
        let hundredths = digits.next().unwrap_or(0);
        let round_up = digits.next().is_some_and(|d| d >= 5);

        let cents = dollars
            .checked_mul(100)
            .and_then(|c| c.checked_add(tenths * 10 + hundredths + i64::from(round_up)))
            .filter(|c| *c <= MAX_ABS_CENTS)
            .ok_or(ParseMoneyError::OutOfRange)?;
        Ok(Self(if negative { -cents } else { cents }))
    }

    /// Formats the amount for an editable text field: no `$`, no thousands
    /// separators, always two decimals (e.g. `"-1234.50"`).
    #[must_use]
    pub fn to_input_string(self) -> String {
        let sign = if self.is_negative() { "-" } else { "" };
        let abs = self.0.unsigned_abs();
        format!("{sign}{}.{:02}", abs / 100, abs % 100)
    }
}

/// Removes one leading `-` or `+`, returning `true` if it was a minus.
fn strip_sign(text: &mut String) -> bool {
    match text.chars().next() {
        Some('-') => {
            text.remove(0);
            true
        }
        Some('+') => {
            text.remove(0);
            false
        }
        _ => false,
    }
}

impl fmt::Display for Money {
    /// Formats as `$1,234.56` or `-$1,234.56`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = if self.is_negative() { "-" } else { "" };
        let abs = self.0.unsigned_abs();
        let dollars = (abs / 100).to_string();
        let mut grouped = String::with_capacity(dollars.len() + dollars.len() / 3);
        for (i, digit) in dollars.chars().enumerate() {
            if i > 0 && (dollars.len() - i).is_multiple_of(3) {
                grouped.push(',');
            }
            grouped.push(digit);
        }
        write!(f, "{sign}${grouped}.{:02}", abs % 100)
    }
}

/// Sign of an amount, for colouring balances (negative red, positive green).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tone {
    /// Greater than zero.
    Positive,
    /// Exactly zero.
    Zero,
    /// Less than zero.
    Negative,
}

impl Money {
    /// Which colour the amount should be shown in.
    #[must_use]
    pub fn tone(self) -> Tone {
        match self.0.signum() {
            1 => Tone::Positive,
            -1 => Tone::Negative,
            _ => Tone::Zero,
        }
    }
}

impl FromStr for Money {
    type Err = ParseMoneyError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl Add for Money {
    type Output = Self;

    fn add(self, rhs: Self) -> Self {
        Self(self.0 + rhs.0)
    }
}

impl AddAssign for Money {
    fn add_assign(&mut self, rhs: Self) {
        self.0 += rhs.0;
    }
}

impl Sub for Money {
    type Output = Self;

    fn sub(self, rhs: Self) -> Self {
        Self(self.0 - rhs.0)
    }
}

impl SubAssign for Money {
    fn sub_assign(&mut self, rhs: Self) {
        self.0 -= rhs.0;
    }
}

impl Neg for Money {
    type Output = Self;

    fn neg(self) -> Self {
        Self(-self.0)
    }
}

impl Sum for Money {
    fn sum<I: Iterator<Item = Self>>(iter: I) -> Self {
        Self(iter.map(|m| m.0).sum())
    }
}

impl<'a> Sum<&'a Money> for Money {
    fn sum<I: Iterator<Item = &'a Money>>(iter: I) -> Self {
        iter.copied().sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod parse {
        use super::*;

        fn cents(input: &str) -> i64 {
            Money::parse(input)
                .unwrap_or_else(|e| panic!("`{input}` failed to parse: {e}"))
                .cents()
        }

        #[test]
        fn reads_whole_dollars() {
            assert_eq!(cents("12"), 1200);
        }

        #[test]
        fn reads_two_decimal_places() {
            assert_eq!(cents("12.34"), 1234);
        }

        #[test]
        fn pads_single_decimal_place() {
            assert_eq!(cents("12.5"), 1250);
        }

        #[test]
        fn accepts_leading_decimal_point() {
            assert_eq!(cents(".5"), 50);
        }

        #[test]
        fn accepts_trailing_decimal_point() {
            assert_eq!(cents("7."), 700);
        }

        #[test]
        fn rounds_third_decimal_half_up() {
            assert_eq!(cents("10.005"), 1001);
        }

        #[test]
        fn rounds_third_decimal_down_below_half() {
            assert_eq!(cents("10.0049"), 1000);
        }

        #[test]
        fn rounding_carries_into_dollars() {
            assert_eq!(cents("0.999"), 100);
        }

        #[test]
        fn rounds_negative_half_away_from_zero() {
            assert_eq!(cents("-1.005"), -101);
        }

        #[test]
        fn ignores_dollar_sign_commas_and_whitespace() {
            assert_eq!(cents("  $1,234.56 "), 123_456);
        }

        #[test]
        fn accepts_minus_before_dollar_sign() {
            assert_eq!(cents("-$5.25"), -525);
        }

        #[test]
        fn accepts_minus_after_dollar_sign() {
            assert_eq!(cents("$-5.25"), -525);
        }

        #[test]
        fn accepts_explicit_plus_sign() {
            assert_eq!(cents("+3"), 300);
        }

        #[test]
        fn rejects_empty_input() {
            assert_eq!(Money::parse("   "), Err(ParseMoneyError::Empty));
        }

        #[test]
        fn rejects_lone_dollar_sign() {
            assert_eq!(Money::parse("$"), Err(ParseMoneyError::Empty));
        }

        #[test]
        fn rejects_letters() {
            assert!(matches!(
                Money::parse("12a"),
                Err(ParseMoneyError::Invalid(_))
            ));
        }

        #[test]
        fn rejects_two_decimal_points() {
            assert!(matches!(
                Money::parse("1.2.3"),
                Err(ParseMoneyError::Invalid(_))
            ));
        }

        #[test]
        fn rejects_lone_decimal_point() {
            assert!(matches!(
                Money::parse("."),
                Err(ParseMoneyError::Invalid(_))
            ));
        }

        #[test]
        fn rejects_amounts_above_one_trillion() {
            assert_eq!(
                Money::parse("1000000000000.01"),
                Err(ParseMoneyError::OutOfRange)
            );
        }

        #[test]
        fn invalid_error_message_includes_input() {
            let err = Money::parse("abc").unwrap_err();
            assert_eq!(err.to_string(), "`abc` is not a valid amount");
        }
    }

    mod display {
        use super::*;

        #[test]
        fn formats_with_dollar_sign_and_cents() {
            assert_eq!(Money::from_cents(1250).to_string(), "$12.50");
        }

        #[test]
        fn groups_thousands() {
            assert_eq!(Money::from_cents(123_456_789).to_string(), "$1,234,567.89");
        }

        #[test]
        fn puts_minus_before_dollar_sign() {
            assert_eq!(Money::from_cents(-1_761_428).to_string(), "-$17,614.28");
        }

        #[test]
        fn pads_small_amounts() {
            assert_eq!(Money::from_cents(5).to_string(), "$0.05");
        }
    }

    mod to_input_string {
        use super::*;

        #[test]
        fn omits_symbol_and_separators() {
            assert_eq!(Money::from_cents(123_450).to_input_string(), "1234.50");
        }

        #[test]
        fn keeps_minus_sign() {
            assert_eq!(Money::from_cents(-5).to_input_string(), "-0.05");
        }

        #[test]
        fn round_trips_through_parse() {
            let m = Money::from_cents(-98_765);
            assert_eq!(Money::parse(&m.to_input_string()), Ok(m));
        }
    }

    mod tone {
        use super::*;

        #[test]
        fn positive() {
            assert_eq!(Money::from_cents(1).tone(), Tone::Positive);
        }

        #[test]
        fn zero() {
            assert_eq!(Money::ZERO.tone(), Tone::Zero);
        }

        #[test]
        fn negative() {
            assert_eq!(Money::from_cents(-1).tone(), Tone::Negative);
        }
    }

    #[test]
    fn sum_adds_all_amounts() {
        let total: Money = [100, 250, -50].map(Money::from_cents).iter().sum();
        assert_eq!(total, Money::from_cents(300));
    }

    #[test]
    fn serializes_as_cents() {
        let json = serde_json::to_string(&Money::from_cents(1234)).unwrap();
        assert_eq!(json, "1234");
    }
}
