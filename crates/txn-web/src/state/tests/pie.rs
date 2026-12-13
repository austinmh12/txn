use super::*;

mod slice_path {
    use super::*;

    #[test]
    fn quarter_wedge_runs_from_top_to_right_through_the_centre() {
        assert_eq!(
            slice_path(0.0, 0.25, (0.0, 1.0)),
            "M100.00,4.00 A96.00,96.00 0 0 1 196.00,100.00 L100.00,100.00 Z"
        );
    }

    #[test]
    fn quarter_ring_sector_returns_along_the_inner_radius() {
        assert_eq!(
            slice_path(0.0, 0.25, (0.5, 1.0)),
            "M100.00,4.00 A96.00,96.00 0 0 1 196.00,100.00 \
             L148.00,100.00 A48.00,48.00 0 0 0 100.00,52.00 Z"
        );
    }

    #[test]
    fn more_than_half_a_turn_uses_the_large_arc_flag() {
        assert!(slice_path(0.0, 0.75, (0.0, 1.0)).contains("0 1 1 4.00,100.00"));
    }

    #[test]
    fn half_turn_is_not_a_large_arc() {
        assert!(slice_path(0.0, 0.5, (0.0, 1.0)).contains("96.00,96.00 0 0 1 100.00,196.00"));
    }

    #[test]
    fn full_ring_is_two_circles_for_the_even_odd_hole() {
        let path = slice_path(0.0, 1.0, (0.5, 1.0));
        assert_eq!(path.matches('M').count(), 2);
    }

    #[test]
    fn full_ring_uses_both_radii() {
        let path = slice_path(0.0, 1.0, (0.5, 1.0));
        assert!(path.contains("A96.00,96.00") && path.contains("A48.00,48.00"));
    }

    #[test]
    fn full_disc_is_a_single_circle() {
        assert_eq!(slice_path(0.0, 1.0, (0.0, 0.32)).matches('M').count(), 1);
    }

    #[test]
    fn slice_starting_mid_turn_starts_at_bottom() {
        assert!(slice_path(0.5, 0.75, (0.0, 1.0)).starts_with("M100.00,196.00 "));
    }
}

#[test]
fn aria_label_names_the_section_and_rows() {
    assert_eq!(
        aria_label("Debit", "Category"),
        "Debit by category: month, year to date and all time"
    );
}

mod pie_point {
    use super::*;

    fn close(a: (f64, f64), b: (f64, f64)) -> bool {
        (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9
    }

    #[test]
    fn centre_of_the_box_is_the_centre_of_the_pie() {
        assert!(close(pie_point(90.0, 90.0, 180.0, 180.0), (0.0, 0.0)));
    }

    #[test]
    fn right_edge_of_the_outer_ring_is_radius_one() {
        // The outer radius is 96 of the 200-unit viewBox, drawn 180 px wide.
        let x = 90.0 + 90.0 * RADIUS / CENTER;
        assert!(close(pie_point(x, 90.0, 180.0, 180.0), (1.0, 0.0)));
    }

    #[test]
    fn y_grows_downwards() {
        let y = 90.0 + 45.0 * RADIUS / CENTER;
        assert!(close(pie_point(90.0, y, 180.0, 180.0), (0.0, 0.5)));
    }

    #[test]
    fn scales_with_the_drawn_size() {
        assert!(close(
            pie_point(50.0, 50.0, 100.0, 100.0),
            pie_point(90.0, 90.0, 180.0, 180.0)
        ));
    }

    #[test]
    fn empty_box_maps_outside_the_pie() {
        let (x, _) = pie_point(0.0, 0.0, 0.0, 0.0);
        assert!(x.is_nan() || x.abs() > 1.0);
    }
}
