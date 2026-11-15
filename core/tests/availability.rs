mod common;

use common::{MINUTE, after, at, reply, say, spoke, t0, turn};
use junior_core::quiet::Quiet;
use junior_core::{Availability, BodyCommand, Event, Intent, Junior, Reminder, Speech, Step};

#[test]
fn the_strictest_reason_wins() {
    let now = t0().instant;
    let mut quiet = Quiet::default();

    assert_eq!(Availability::default().speech(now), Speech::Free);
    assert!(Availability::default().may_take_initiative(now));

    assert_eq!(Availability::combine(true, false, &quiet).speech(now), Speech::SystemVoice);

    quiet.start(5.0, now);
    let quiet_only = Availability::combine(false, false, &quiet);
    assert_eq!(quiet_only.speech(now), Speech::SystemVoice);
    assert!(!quiet_only.may_take_initiative(now));
    // A quiet ends by itself, without a new value.
    assert_eq!(quiet_only.speech(now + 5 * MINUTE), Speech::Free);

    assert_eq!(Availability::combine(true, false, &quiet).speech(now + 5 * MINUTE), Speech::SystemVoice);

    // A meeting is the strictest: only the shortest fixed sentence, quiet or not.
    let in_meeting = Availability::combine(true, true, &quiet);
    assert_eq!(in_meeting.speech(now), Speech::Brief);
    assert_eq!(in_meeting.speech(now + 5 * MINUTE), Speech::Brief);
    assert!(!in_meeting.may_take_initiative(now + 5 * MINUTE));
}

#[test]
fn junior_combines_its_own_reasons() {
    let mut junior = Junior::default();
    turn(&mut junior, spoke(), reply([Intent::BeQuiet { minutes: 5.0 }]), t0());
    assert!(!junior.availability().may_take_initiative(t0().instant));
    assert!(junior.availability().may_take_initiative(after(t0(), 5).instant));

    turn(&mut junior, spoke(), reply([say("buenas noches"), Intent::Sleep]), after(t0(), 5));
    assert_eq!(junior.availability().speech(after(t0(), 60).instant), Speech::SystemVoice);
}

#[test]
fn when_junior_cant_talk_freely_an_initiative_is_dropped_and_a_reminder_is_a_fixed_sentence() {
    let laundry = Reminder { id: 1, what: "la ropa".into(), at: at("2026-11-12 18:51") };
    let fixed = Step::Say(vec![BodyCommand::Notice("Recordatorio: la ropa.".into())].into());

    let mut quiet = Junior::default();
    turn(&mut quiet, spoke(), reply([Intent::BeQuiet { minutes: 10.0 }]), t0());
    let mut asleep = Junior::default();
    turn(&mut asleep, spoke(), reply([Intent::Sleep]), t0());

    for junior in [&mut quiet, &mut asleep] {
        assert_eq!(junior.start_turn(Event::NobodyTalked { minutes: 25, roll: 0 }, t0()), Step::Nothing);
        assert_eq!(junior.start_turn(Event::ReminderDue(vec![laundry.clone()]), t0()), fixed);
    }

    // Once the quiet is over, Junior asks the model again.
    let step = quiet.start_turn(Event::ReminderDue(vec![laundry]), after(t0(), 10));
    assert!(matches!(step, Step::AskModel(_)), "{step:?}");
}
