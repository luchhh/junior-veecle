use junior_protocol::State;
use junior_veecle::features::face::display_state;

#[test]
fn display_state_priority() {
    // (sleeping, speaking, thinking, voice)
    assert_eq!(display_state(false, false, false, false), State::Idle);
    assert_eq!(display_state(false, false, false, true), State::Listening);
    assert_eq!(display_state(false, false, true, true), State::Thinking);
    assert_eq!(display_state(false, true, true, true), State::Speaking);
    assert_eq!(display_state(true, true, true, true), State::Sleeping);
}
