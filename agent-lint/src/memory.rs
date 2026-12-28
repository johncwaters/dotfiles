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
    lent(u64::MAX, run)
}

pub fn lent<Answer>(max_bytes: u64, run: impl FnOnce() -> Answer) -> Answer {
    let Ok((soft_limit, hard_limit)) = getrlimit(Resource::RLIMIT_AS) else {
        return run();
    };
    let was_lifted = setrlimit(Resource::RLIMIT_AS, max_bytes.min(hard_limit), hard_limit).is_ok();
    let answer = run();
    if was_lifted && setrlimit(Resource::RLIMIT_AS, soft_limit, hard_limit).is_err() {
        eprintln!("agent-lint could not cap its own memory again");
    }
    answer
}

fn used_processor_seconds() -> u64 {
    let seconds = getrusage(UsageWho::RUSAGE_SELF).map_or(0, |usage| usage.user_time().tv_sec() + usage.system_time().tv_sec());
    u64::try_from(seconds).unwrap_or(0)
}

pub fn with_a_processor_limit_for_children<Answer>(max_seconds: u64, run: impl FnOnce() -> Answer) -> Answer {
    let Ok((soft_limit, hard_limit)) = getrlimit(Resource::RLIMIT_CPU) else {
        return run();
    };
    let inherited_limit = soft_limit.min(used_processor_seconds() + max_seconds);
    let was_lowered = setrlimit(Resource::RLIMIT_CPU, inherited_limit, hard_limit).is_ok();
    let answer = run();
    if was_lowered && setrlimit(Resource::RLIMIT_CPU, soft_limit, hard_limit).is_err() {
        eprintln!("agent-lint could not lift its own processor limit again");
    }
    answer
}

pub fn peak_bytes() -> u64 {
    let peak = getrusage(UsageWho::RUSAGE_SELF).map_or(0, |usage| usage.max_rss());
    u64::try_from(peak).unwrap_or(0) * BYTES_PER_PEAK_UNIT
}
