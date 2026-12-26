use nix::sys::resource::{Resource, UsageWho, getrlimit, getrusage, setrlimit};

const MAX_ADDRESS_BYTES: u64 = 1024 * 1024 * 1024;
const BYTES_PER_PEAK_UNIT: u64 = if cfg!(target_os = "macos") { 1 } else { 1024 };

fn set_soft_limit(max_bytes: u64) -> bool {
    getrlimit(Resource::RLIMIT_AS).is_ok_and(|(_, hard_limit)| setrlimit(Resource::RLIMIT_AS, max_bytes.min(hard_limit), hard_limit).is_ok())
}

pub fn cap() -> bool {
    set_soft_limit(MAX_ADDRESS_BYTES)
}

pub fn uncapped<Answer>(run: impl FnOnce() -> Answer) -> Answer {
    let was_lifted = set_soft_limit(u64::MAX);
    let answer = run();
    if was_lifted && !cap() {
        eprintln!("agent-lint could not cap its own memory again");
    }
    answer
}

pub fn peak_bytes() -> u64 {
    let peak = getrusage(UsageWho::RUSAGE_SELF).map_or(0, |usage| usage.max_rss());
    u64::try_from(peak).unwrap_or(0) * BYTES_PER_PEAK_UNIT
}
