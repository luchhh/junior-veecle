use junior_core::CalendarEvent;
use serde::{Deserialize, Serialize};
use veecle_os::runtime::Storable;

/// The events of the coming days, from all calendars, soonest first. Without calendars it is
/// never written.
#[derive(Debug, Clone, Default, PartialEq, Storable, Serialize, Deserialize)]
pub struct Agenda {
    pub events: Vec<CalendarEvent>,
}
