use txn_core::Money;

use super::*;
use crate::state::tests::fixtures::date;

mod money_class {
    use super::*;

    #[test]
    fn negative_is_neg() {
        assert_eq!(money_class(Money::from_cents(-1)), "neg");
    }

    #[test]
    fn positive_is_pos() {
        assert_eq!(money_class(Money::from_cents(1)), "pos");
    }

    #[test]
    fn zero_is_unstyled() {
        assert_eq!(money_class(Money::ZERO), "");
    }
}

mod dates {
    use super::*;

    #[test]
    fn input_value_is_iso() {
        assert_eq!(date_input_value(date(2026, 1, 5)), "2026-01-05");
    }
}

mod parse_id {
    use super::*;

    #[test]
    fn reads_number() {
        assert_eq!(parse_id("42"), Some(42));
    }

    #[test]
    fn empty_is_none() {
        assert_eq!(parse_id(""), None);
    }
}

mod change_class {
    use txn_core::Tone;

    use super::*;

    #[test]
    fn rise_is_pos() {
        assert_eq!(change_class(Tone::Positive), "pos");
    }

    #[test]
    fn fall_is_neg() {
        assert_eq!(change_class(Tone::Negative), "neg");
    }

    #[test]
    fn unchanged_is_flat() {
        assert_eq!(change_class(Tone::Zero), "flat");
    }
}

mod series_hex {
    use super::*;

    #[test]
    fn first_slot_is_palette_blue() {
        assert_eq!(series_hex(0), "#2a78d6");
    }

    #[test]
    fn pads_leading_zeros() {
        assert_eq!(series_hex(5), "#008300");
    }
}
