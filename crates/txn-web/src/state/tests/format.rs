use txn_core::Money;
use txn_core::chart::MAX_SERIES;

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

mod slice_color {
    use super::*;

    #[test]
    fn a_shown_slice_uses_its_series_colour() {
        assert_eq!(slice_color(2, false), "var(--series-2)");
    }

    #[test]
    fn the_rest_slice_is_neutral_grey() {
        assert_eq!(slice_color(5, true), "var(--pie-rest)");
    }
}

mod series_color {
    use super::*;

    #[test]
    fn refers_to_slot_variable() {
        assert_eq!(series_color(0), "var(--series-0)");
    }

    #[test]
    fn wraps_past_last_slot() {
        assert_eq!(series_color(MAX_SERIES + 2), "var(--series-2)");
    }
}

mod rgb_hex {
    use super::*;

    #[test]
    fn pads_leading_zeros() {
        assert_eq!(rgb_hex(0x0000_8300), "#008300");
    }
}

mod role_class {
    use txn_core::colors::ColorRole;

    use super::*;

    #[test]
    fn good_is_pos() {
        assert_eq!(role_class(ColorRole::Good), "pos");
    }

    #[test]
    fn bad_is_neg() {
        assert_eq!(role_class(ColorRole::Bad), "neg");
    }
}

mod text_class {
    use super::*;

    #[test]
    fn good_is_green_text() {
        assert_eq!(text_class(ColorRole::Good), "text-good");
    }

    #[test]
    fn bad_is_red_text() {
        assert_eq!(text_class(ColorRole::Bad), "text-bad");
    }

    #[test]
    fn neutral_keeps_normal_text() {
        assert_eq!(text_class(ColorRole::Neutral), "");
    }
}
