mod common;

use common::{after, at, heard, meeting, reply, say, spoke, t0, turn, with_camera};
use junior_core::calendar::{GRACE, meeting_until};
use junior_core::camera::CAMERA_OFF;
use junior_core::reminders::IN_MEETING;
use junior_core::{BodyCommand, Event, Intent, Junior, PartStat, Plan, Reminder, ReminderChange, Speech, Step};
use junior_protocol::Emotion;

// t0 is 18:51:30.

/// A Junior with the Daily from 18:55 to 19:10; it lasts until 19:25 with the grace time.
fn with_daily() -> Junior {
    let mut junior = Junior::default();
    junior.set_agenda(Some(vec![meeting("Daily", "2026-11-12 18:55", "2026-11-12 19:10")]), t0().local);
    junior
}

fn happy() -> Step {
    Step::Say(vec![BodyCommand::Emotion(Emotion::Happy)].into())
}

#[test]
fn a_meeting_lasts_until_its_end_and_the_grace_time() {
    let daily = meeting("Daily", "2026-11-12 18:55", "2026-11-12 19:10");
    assert_eq!(GRACE, chrono::TimeDelta::minutes(15));
    assert_eq!(meeting_until(std::slice::from_ref(&daily), at("2026-11-12 18:54")), None);
    assert_eq!(meeting_until(std::slice::from_ref(&daily), at("2026-11-12 18:55")), Some(at("2026-11-12 19:25")));
    assert_eq!(meeting_until(std::slice::from_ref(&daily), at("2026-11-12 19:24")), Some(at("2026-11-12 19:25")));
    assert_eq!(meeting_until(std::slice::from_ref(&daily), at("2026-11-12 19:25")), None);

    // The next one starts within the grace time: one meeting, until the end of the last.
    let one_on_one = meeting("1:1", "2026-11-12 19:20", "2026-11-12 19:50");
    let planning = meeting("Planning", "2026-11-12 20:05", "2026-11-12 20:30");
    let agenda = [planning, daily.clone(), one_on_one];
    assert_eq!(meeting_until(&agenda, at("2026-11-12 19:00")), Some(at("2026-11-12 20:45")));

    // Declined, it is no meeting.
    let declined = junior_core::CalendarEvent { mine: Some(PartStat::Declined), ..daily };
    assert_eq!(meeting_until(&[declined], at("2026-11-12 19:00")), None);
}

#[test]
fn junior_sleeps_through_a_meeting_and_wakes_up_after_it() {
    let mut junior = with_daily();
    assert_eq!(junior.next_calendar_event(t0().local), Some((at("2026-11-12 18:55"), Event::MeetingStarted)));

    let in_meeting = after(t0(), 4);
    assert_eq!(junior.start_turn(Event::MeetingStarted, in_meeting), Step::Nothing);
    assert!(junior.is_asleep());
    assert_eq!(junior.availability().speech(in_meeting.instant), Speech::Brief);
    assert_eq!(junior.next_calendar_event(in_meeting.local), Some((at("2026-11-12 19:25"), Event::MeetingEnded)));

    // Nothing it hears goes to the cloud, and it takes no initiative.
    assert_eq!(junior.start_turn(spoke(), in_meeting), Step::CheckWakePhrase);
    assert_eq!(junior.start_turn(Event::NobodyTalked { minutes: 25, roll: 0 }, in_meeting), Step::Nothing);

    // At 19:24 the meeting goes on.
    assert_eq!(junior.start_turn(Event::MeetingEnded, after(t0(), 33)), Step::Nothing);
    assert!(junior.is_asleep());

    let ended = after(t0(), 34);
    assert_eq!(junior.start_turn(Event::MeetingEnded, ended), happy());
    assert!(!junior.is_asleep());
    assert_eq!(junior.availability().speech(ended.instant), Speech::Free);
    assert_eq!(junior.next_calendar_event(ended.local), None);
}

#[test]
fn a_meeting_going_on_puts_junior_to_sleep_at_once() {
    // E.g. after a restart in the middle of the Daily.
    let mut junior = with_daily();
    let now = after(t0(), 10);
    assert_eq!(junior.next_calendar_event(now.local), Some((now.local, Event::MeetingStarted)));
    junior.start_turn(Event::MeetingStarted, now);
    assert!(junior.is_asleep());
}

#[test]
fn a_due_reminder_in_a_meeting_is_only_named_and_postponed() {
    let mut junior = with_daily();
    let now = after(t0(), 10);
    junior.start_turn(Event::MeetingStarted, now);

    let laundry = Reminder { id: 1, what: "la ropa".into(), at: at("2026-11-12 19:00") };
    let step = junior.start_turn(Event::ReminderDue(vec![laundry.clone()]), now);
    assert_eq!(
        step,
        Step::Say(Plan {
            body: vec![BodyCommand::Notice(IN_MEETING.into())],
            reminders: ReminderChange {
                postpone: vec![Reminder { at: at("2026-11-12 19:25"), ..laundry }],
                ..ReminderChange::default()
            },
            ..Plan::default()
        })
    );
}

#[test]
fn a_reminder_after_the_meeting_is_said_normally_even_before_junior_noticed_the_end() {
    let mut junior = with_daily();
    junior.start_turn(Event::MeetingStarted, after(t0(), 10));

    // The reminder comes before the end of the meeting is handled.
    let laundry = Reminder { id: 1, what: "la ropa".into(), at: at("2026-11-12 19:25") };
    let step = junior.start_turn(Event::ReminderDue(vec![laundry]), after(t0(), 34));
    assert!(matches!(step, Step::AskModel(_)), "{step:?}");
    assert!(!junior.is_asleep());
}

#[test]
fn woken_up_in_a_meeting_junior_stays_awake_until_it_ends() {
    let mut junior = Junior::default();
    junior.set_agenda(Some(vec![
        meeting("Daily", "2026-11-12 18:55", "2026-11-12 19:10"),
        meeting("Planning", "2026-11-12 20:00", "2026-11-12 21:00"),
    ]), t0().local);
    junior.start_turn(Event::MeetingStarted, after(t0(), 4));

    let woken = after(t0(), 8);
    let step = junior.start_turn(heard("Junior, despierta", -0.4), woken);
    assert_eq!(step, Step::HeardWakePhrase(Some(vec![BodyCommand::Emotion(Emotion::Happy)].into())));
    assert_eq!(junior.availability().speech(woken.instant), Speech::Free);
    assert_eq!(junior.next_calendar_event(woken.local), Some((at("2026-11-12 19:25"), Event::MeetingStarted)));
    assert_eq!(junior.start_turn(Event::MeetingStarted, woken), Step::Nothing);
    assert!(!junior.is_asleep());

    // The Daily is over; the Planning sends it to sleep again.
    let later = after(t0(), 34);
    assert_eq!(junior.start_turn(Event::MeetingStarted, later), Step::Nothing);
    // First its alert, 5 minutes before.
    let Some((alert, upcoming)) = junior.next_calendar_event(later.local) else { panic!() };
    assert_eq!(alert, at("2026-11-12 19:55"));
    assert!(matches!(junior.start_turn(upcoming, after(t0(), 64)), Step::AskModel(_)));
    assert_eq!(junior.next_calendar_event(after(t0(), 64).local), Some((at("2026-11-12 20:00"), Event::MeetingStarted)));
    junior.start_turn(Event::MeetingStarted, after(t0(), 69));
    assert!(junior.is_asleep());
}

#[test]
fn asleep_before_the_meeting_junior_is_brief_in_it_and_asleep_after_it() {
    let mut junior = with_daily();
    turn(&mut junior, spoke(), reply([say("buenas noches"), Intent::Sleep]), t0());

    let in_meeting = after(t0(), 4);
    junior.start_turn(Event::MeetingStarted, in_meeting);
    assert_eq!(junior.availability().speech(in_meeting.instant), Speech::Brief);

    assert_eq!(junior.start_turn(Event::MeetingEnded, after(t0(), 34)), Step::Nothing);
    assert!(junior.is_asleep());
    assert_eq!(junior.availability().speech(after(t0(), 34).instant), Speech::SystemVoice);
}

#[test]
fn the_camera_turns_off_when_a_meeting_starts() {
    let mut junior = with_camera(t0());
    junior.set_agenda(Some(vec![meeting("Daily", "2026-11-12 18:55", "2026-11-12 19:10")]), t0().local);
    let step = junior.start_turn(Event::MeetingStarted, after(t0(), 4));
    assert_eq!(step, Step::Say(vec![BodyCommand::Notice(CAMERA_OFF.into())].into()));
    assert_eq!(junior.camera_until(), None);
}

#[test]
fn a_cancelled_meeting_wakes_junior_up() {
    let mut junior = with_daily();
    let now = after(t0(), 10);
    junior.start_turn(Event::MeetingStarted, now);

    junior.set_agenda(Some(vec![]), t0().local);
    assert_eq!(junior.next_calendar_event(now.local), Some((now.local, Event::MeetingEnded)));
    assert_eq!(junior.start_turn(Event::MeetingEnded, now), happy());
}

#[test]
fn without_calendars_nothing_changes() {
    assert_eq!(Junior::default().next_calendar_event(t0().local), None);
}
