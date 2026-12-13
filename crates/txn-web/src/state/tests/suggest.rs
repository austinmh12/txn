use super::{Key, Suggest};

fn opened() -> Suggest {
    Suggest::opened()
}

#[test]
fn default_should_be_closed() {
    assert!(!Suggest::closed().is_open());
}

#[test]
fn opened_should_have_no_highlight() {
    assert_eq!(opened().highlight(), None);
}

#[test]
fn opened_should_be_open() {
    assert!(opened().is_open());
}

#[test]
fn down_should_highlight_first_suggestion() {
    assert_eq!(opened().key(Key::Down, 3).state.highlight(), Some(0));
}

#[test]
fn down_should_wrap_to_first() {
    let state = (0..3).fold(opened(), |s, _| s.key(Key::Down, 3).state);
    assert_eq!(state.key(Key::Down, 3).state.highlight(), Some(0));
}

#[test]
fn up_should_highlight_last_suggestion() {
    assert_eq!(opened().key(Key::Up, 3).state.highlight(), Some(2));
}

#[test]
fn down_should_open_a_closed_list() {
    assert!(Suggest::closed().key(Key::Down, 3).state.is_open());
}

#[test]
fn arrows_should_not_be_handled_without_suggestions() {
    assert!(!opened().key(Key::Down, 0).handled);
}

#[test]
fn enter_should_pick_the_highlighted_suggestion() {
    let state = opened().key(Key::Down, 3).state.key(Key::Down, 3).state;
    assert_eq!(state.key(Key::Enter, 3).picked, Some(1));
}

#[test]
fn enter_should_close_after_picking() {
    let state = opened().key(Key::Down, 3).state;
    assert!(!state.key(Key::Enter, 3).state.is_open());
}

#[test]
fn enter_without_highlight_should_be_left_to_the_form() {
    assert!(!opened().key(Key::Enter, 3).handled);
}

#[test]
fn enter_should_ignore_a_highlight_past_the_list() {
    let state = opened().key(Key::Up, 3).state;
    assert_eq!(state.key(Key::Enter, 1).picked, None);
}

#[test]
fn escape_should_close_an_open_list() {
    let outcome = opened().key(Key::Escape, 3);
    assert_eq!((outcome.state.is_open(), outcome.handled), (false, true));
}

#[test]
fn escape_on_a_closed_list_should_be_left_alone() {
    assert!(!Suggest::closed().key(Key::Escape, 3).handled);
}

#[test]
fn key_name_should_map_arrows_enter_and_escape() {
    let keys = ["ArrowDown", "ArrowUp", "Enter", "Escape", "a"].map(Key::from_name);
    assert_eq!(
        keys,
        [
            Some(Key::Down),
            Some(Key::Up),
            Some(Key::Enter),
            Some(Key::Escape),
            None
        ]
    );
}
