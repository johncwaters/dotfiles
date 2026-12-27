use std::cell::Cell;
use std::time::{Duration, Instant};

pub const PRE_EDIT_BUDGET: Duration = Duration::from_millis(3500);
pub const POST_EDIT_BUDGET: Duration = Duration::from_secs(16);

thread_local! {
    static ACTIVE_DEADLINE: Cell<Option<Instant>> = const { Cell::new(None) };
}

struct Restore(Option<Instant>);

impl Drop for Restore {
    fn drop(&mut self) {
        ACTIVE_DEADLINE.with(|slot| slot.set(self.0));
    }
}

pub fn within<Answer>(budget: Duration, work: impl FnOnce() -> Answer) -> Answer {
    let limit = Instant::now() + budget;
    let previous = ACTIVE_DEADLINE.with(|slot| {
        let earlier = slot.get();
        slot.set(Some(earlier.map_or(limit, |existing| existing.min(limit))));
        earlier
    });
    let _restore = Restore(previous);
    work()
}

pub fn active() -> Option<Instant> {
    ACTIVE_DEADLINE.with(Cell::get)
}

pub fn clamped(default_budget: Duration) -> Instant {
    let local = Instant::now() + default_budget;
    active().map_or(local, |shared| shared.min(local))
}

pub fn is_expired() -> bool {
    active().is_some_and(|limit| Instant::now() >= limit)
}
