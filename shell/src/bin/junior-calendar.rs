/// Junior — calendar check.
///
/// Reads the calendars in `JUNIOR_CALENDARS` (or `.env`) and prints what the model sees and
/// when Junior announces each event, to check them without running Junior, on the laptop or
/// on the robot:
///
/// ```sh
/// cargo run --bin junior-calendar
/// ```
use chrono::{Local, TimeDelta};
use junior_core::calendar::DAYS_IN_PROMPT;
use junior_veecle::features::calendar::feed;

#[veecle_os::osal::std::main(telemetry = false)]
async fn main() {
    dotenvy::dotenv().ok();
    let feeds = feed::feeds_from_env();
    if feeds.is_empty() {
        eprintln!("JUNIOR_CALENDARS is empty");
        return;
    }
    let client = reqwest::Client::new();
    let now = Local::now();
    let mut agenda = Vec::new();
    for feed in &feeds {
        match feed.fetch(&client).await {
            Ok(ics) => {
                let events = feed::parse(&ics, &feed.email, now - TimeDelta::days(1), now + TimeDelta::days(DAYS_IN_PROMPT + 1));
                println!("{}: {} events in the coming days", feed.email, events.len());
                agenda.extend(events);
            }
            Err(e) => eprintln!("{}: {e}", feed.email),
        }
    }
    println!("\n{}", junior_core::calendar::context(&agenda, now));

    // When Junior will announce each event.
    println!("\nAlerts:");
    for event in agenda.iter().filter(|e| e.start > now) {
        for at in event.alert_times() {
            println!("- {}: {}", at.format("%A %Y-%m-%d %H:%M"), junior_core::calendar::upcoming_sentence(event, at));
        }
    }
}
