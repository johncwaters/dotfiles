use super::commands::command_at_a_write;
use super::workspace::{Side, Workspace, linted_path};
use super::{LintedFile, Linter};
use crate::deadline;
use crate::memory::{lent, with_a_processor_limit_for_children};
use crate::repository_lint::engine::kill_with_descendants;
use nix::unistd::Pid;
use std::fs::File;
use std::process::{Child, Stdio};
use std::sync::mpsc::{Receiver, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

const ANSWER_DEADLINE: Duration = Duration::from_millis(3000);
const MAX_PROCESSOR_SECONDS: u64 = 10;

pub struct Runs {
    linters: Vec<Linter>,
    still_running: Arc<Mutex<Vec<(Linter, Pid)>>>,
    are_all_done: Receiver<()>,
    must_end_at: Instant,
}

fn started_linter(linter: Linter, workspace: &Workspace, files: &[LintedFile]) -> Option<Child> {
    let is_kept = |side: Side, file: &LintedFile| side == Side::After || !file.before.is_empty();
    let linted = files.iter().enumerate().filter(|(_, file)| file.linters.contains(&linter));
    let linted_paths: Vec<String> = linted.flat_map(|(index, file)| Side::BOTH.into_iter().filter(|side| is_kept(*side, file)).map(move |side| linted_path(side, index, file))).collect();
    if linted_paths.is_empty() {
        return None;
    }
    let output = File::create(workspace.output_path(linter)).ok()?;
    let mut command = command_at_a_write(linter, workspace)?;
    command.args(linted_paths).stdin(Stdio::null()).stdout(output).stderr(Stdio::null());
    with_a_processor_limit_for_children(MAX_PROCESSOR_SECONDS, || lent(linter.max_address_bytes(), || command.spawn())).ok()
}

fn process_id_of(child: &Child) -> Option<Pid> {
    i32::try_from(child.id()).ok().map(Pid::from_raw)
}

fn kill_remaining(still_running: &Mutex<Vec<(Linter, Pid)>>) -> Vec<Linter> {
    let remaining: Vec<(Linter, Pid)> = std::mem::take(&mut *still_running.lock().unwrap_or_else(PoisonError::into_inner));
    for (_, process_id) in &remaining {
        kill_with_descendants(process_id.as_raw());
    }
    remaining.into_iter().map(|(linter, _)| linter).collect()
}

impl Runs {
    pub fn start(workspace: &Workspace, files: &[LintedFile]) -> Option<Self> {
        if deadline::is_expired() {
            return None;
        }
        let must_end_at = deadline::clamped(ANSWER_DEADLINE);
        let (linters, children): (Vec<Linter>, Vec<Child>) = Linter::ALL.into_iter().filter_map(|linter| Some((linter, started_linter(linter, workspace, files)?))).unzip();
        let running_pairs: Vec<(Linter, Pid)> = linters.iter().zip(&children).filter_map(|(linter, child)| Some((*linter, process_id_of(child)?))).collect();
        let still_running = Arc::new(Mutex::new(running_pairs));
        let watched_processes = Arc::clone(&still_running);
        let (all_done, are_all_done) = sync_channel(1);
        let watched = std::thread::Builder::new().spawn(move || {
            for mut child in children {
                let ended = process_id_of(&child);
                child.wait().ok()?;
                watched_processes.lock().unwrap_or_else(PoisonError::into_inner).retain(|(_, process_id)| Some(*process_id) != ended);
            }
            all_done.send(()).ok()
        });
        watched.ok().map(|_| Self { linters, still_running, are_all_done, must_end_at })
    }

    pub fn finished(self, workspace: &Workspace) -> Vec<(Linter, String)> {
        let remaining = self.must_end_at.saturating_duration_since(Instant::now());
        let timed_out = if self.are_all_done.recv_timeout(remaining).is_err() { kill_remaining(&self.still_running) } else { Vec::new() };
        self.linters.iter().filter(|linter| !timed_out.contains(linter)).filter_map(|linter| Some((*linter, workspace.output_of(*linter)?))).collect()
    }
}

impl Drop for Runs {
    fn drop(&mut self) {
        let _ = kill_remaining(&self.still_running);
    }
}
