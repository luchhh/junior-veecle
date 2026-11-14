use std::time::{Duration, Instant};

use junior_veecle::features::initiative::{IDLE_MINUTES, IdleTimer, parse_minutes, random_delay};

#[test]
fn random_delay_stays_in_range() {
    for _ in 0..1000 {
        let delay = random_delay(&IDLE_MINUTES);
        assert!((20 * 60..=30 * 60).contains(&delay.as_secs()), "{delay:?}");
    }
    assert_eq!(random_delay(&(5..=5)), Duration::from_secs(5 * 60));
}

#[test]
fn activity_restarts_the_wait_but_a_retry_does_not() {
    let start = Instant::now();
    let mut timer = IdleTimer::new(start, Duration::from_secs(60));
    assert_eq!(timer.deadline(), start + Duration::from_secs(60));

    // The deadline passed and Junior was quiet: try again later, still idle since the start.
    let later = start + Duration::from_secs(20 * 60);
    timer.retry(later, Duration::from_secs(60));
    assert_eq!(timer.deadline(), later + Duration::from_secs(60));
    assert_eq!(timer.idle_minutes(later), 20);

    timer.activity(later, Duration::from_secs(90));
    assert_eq!(timer.deadline(), later + Duration::from_secs(90));
    assert_eq!(timer.idle_minutes(later), 0);
}

#[test]
fn minutes_parse_from_env() {
    assert_eq!(parse_minutes("1-2"), Some(1..=2));
    assert_eq!(parse_minutes(" 20 - 30 "), Some(20..=30));
    assert_eq!(parse_minutes("30-20"), None);
    assert_eq!(parse_minutes("20"), None);
    assert_eq!(parse_minutes("0-1"), None);
}
