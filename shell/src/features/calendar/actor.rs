/// Calendar actor: reads the user's calendars and publishes the coming days as [Agenda].
///
/// It polls each calendar ([Feed]) every [POLL]: a hook would need Google to reach the robot
/// from the internet. A calendar that can't be read keeps its last events, so a network
/// error never empties the agenda.
use std::time::Duration;

use chrono::{Local, TimeDelta};
use junior_core::CalendarEvent;
use veecle_os::runtime::Writer;

use super::Agenda;
use super::feed::{self, Feed};

const POLL: Duration = Duration::from_secs(120);
const TIMEOUT: Duration = Duration::from_secs(30);
/// The occurrences kept: from yesterday (an event that started then may still go on) to
/// after the days in the prompt.
const BEFORE: TimeDelta = TimeDelta::days(1);
const AHEAD: TimeDelta = TimeDelta::days(junior_core::calendar::DAYS_IN_PROMPT + 1);

#[veecle_os::runtime::actor]
pub async fn calendar_actor(mut agenda_out: Writer<'_, Agenda>) -> std::convert::Infallible {
    let feeds = feed::feeds_from_env();
    if feeds.is_empty() {
        println!("[Calendar] no calendars (JUNIOR_CALENDARS)");
        return std::future::pending().await;
    }
    let client = reqwest::Client::builder().timeout(TIMEOUT).build().unwrap_or_default();
    // Each calendar's last events; None until it was read once.
    let mut read: Vec<Option<Vec<CalendarEvent>>> = vec![None; feeds.len()];
    let mut published: Option<Vec<CalendarEvent>> = None;

    loop {
        let now = Local::now();
        for (feed, last) in feeds.iter().zip(&mut read) {
            match Feed::fetch(feed, &client).await {
                Ok(ics) => {
                    let events = feed::parse(&ics, &feed.email, now - BEFORE, now + AHEAD);
                    if last.as_ref().is_none_or(|l| l.len() != events.len()) {
                        println!("[Calendar] {}: {} events in the coming days", feed.email, events.len());
                    }
                    *last = Some(events);
                }
                Err(e) => eprintln!("[Calendar] {}: can't read it, keeping the last events: {e}", feed.email),
            }
        }

        if read.iter().any(Option::is_some) {
            let mut agenda: Vec<CalendarEvent> = read.iter().flatten().flatten().cloned().collect();
            agenda.sort_by_key(|e| e.start);
            if published.as_ref() != Some(&agenda) {
                agenda_out.write(Agenda { events: agenda.clone() }).await;
                published = Some(agenda);
            }
        }
        tokio::time::sleep(POLL).await;
    }
}
