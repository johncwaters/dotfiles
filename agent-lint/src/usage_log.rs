use std::fs::{OpenOptions, create_dir_all, metadata, rename};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;
const MAX_DETAIL_CHARS: usize = 200;
const SECONDS_PER_DAY: i64 = 86_400;

pub struct UsageEntry<'a> {
    pub command: &'a str,
    pub agent: &'a str,
    pub outcome: &'a str,
    pub duration_ms: u128,
    pub rules: &'a [String],
    pub detail: &'a str,
}

pub fn path() -> Option<PathBuf> {
    Some(crate::crash_log::state_dir()?.join("usage.tsv"))
}

fn utc_timestamp_from_secs(unix_secs: u64) -> String {
    let total_secs = i64::try_from(unix_secs).unwrap_or(0);
    let days = total_secs.div_euclid(SECONDS_PER_DAY);
    let day_secs = total_secs.rem_euclid(SECONDS_PER_DAY);
    let shifted_days = days + 719_468;
    let era = shifted_days.div_euclid(146_097);
    let day_of_era = shifted_days - era * 146_097;
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_part = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_part + 2) / 5 + 1;
    let month = if month_part < 10 { month_part + 3 } else { month_part - 9 };
    let year = year + i64::from(month <= 2);
    let hour = day_secs / 3600;
    let minute = (day_secs % 3600) / 60;
    let second = day_secs % 60;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

fn utc_timestamp() -> String {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |duration| duration.as_secs());
    utc_timestamp_from_secs(secs)
}

fn sanitize(text: &str) -> String {
    let cleaned: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if cleaned.is_empty() {
        return "-".to_owned();
    }
    cleaned.chars().take(MAX_DETAIL_CHARS).collect()
}

fn rotate_if_large(log_path: &Path) {
    if metadata(log_path).ok().is_some_and(|file_meta| file_meta.len() > MAX_LOG_BYTES) {
        rename(log_path, log_path.with_extension("tsv.1")).ok();
    }
}

fn try_record(entry: &UsageEntry<'_>) -> Option<()> {
    let log_path = path()?;
    let log_dir = log_path.parent()?;
    create_dir_all(log_dir).ok()?;
    let lock_file = OpenOptions::new().create(true).write(true).truncate(false).open(log_dir.join("usage.lock")).ok()?;
    lock_file.lock().ok()?;
    rotate_if_large(&log_path);
    let timestamp = utc_timestamp();
    let command = sanitize(entry.command);
    let agent = sanitize(entry.agent);
    let outcome = sanitize(entry.outcome);
    let rules = if entry.rules.is_empty() { "-".to_owned() } else { sanitize(&entry.rules.join(",")) };
    let detail = sanitize(entry.detail);
    let row = format!("{timestamp}\t{}\t{command}\t{agent}\t{outcome}\t{}\t{rules}\t{detail}\n", crate::build::SOURCE_HASH, entry.duration_ms);
    let mut log = OpenOptions::new().create(true).append(true).open(log_path).ok()?;
    log.write_all(row.as_bytes()).ok()
}

pub fn record(entry: &UsageEntry<'_>) {
    let _ = try_record(entry);
}
