use super::commands::command_for;
use super::workspace::{Side, Workspace, linted_path};
use super::{LintedFile, Linter};
use crate::memory::{lent, with_a_processor_limit_for_children};
use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use std::fs::File;
use std::process::{Child, Stdio};
use std::sync::mpsc::{Receiver, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

const ANSWER_DEADLINE: Duration = Duration::from_millis(3000);
const MAX_NODE_ADDRESS_BYTES: u64 = u64::MAX;
const MAX_LINTER_ADDRESS_BYTES: u64 = 3_000_000 * 1024;

pub struct Runs {
    linters: Vec<Linter>,
    still_running: Arc<Mutex<Vec<Pid>>>,
    are_all_done: Receiver<()>,
    started_at: Instant,
}

fn started_linter(linter: Linter, workspace: &Workspace, files: &[LintedFile]) -> Option<Child> {
    let is_kept = |side: Side, file: &LintedFile| side == Side::After || !file.before.is_empty();
    let linted = files.iter().enumerate().filter(|(_, file)| file.linters.contains(&linter));
    let linted_paths: Vec<String> = linted.flat_map(|(index, file)| Side::BOTH.into_iter().filter(|side| is_kept(*side, file)).map(move |side| linted_path(side, index, file))).collect();
    if linted_paths.is_empty() {
        return None;
    }
    let output = File::create(workspace.output_path(linter)).ok()?;
    let mut command = command_for(linter, workspace)?;
    command.args(linted_paths).stdin(Stdio::null()).stdout(output).stderr(Stdio::null());
    let max_address_bytes = if linter == Linter::Oxlint { MAX_NODE_ADDRESS_BYTES } else { MAX_LINTER_ADDRESS_BYTES };
    with_a_processor_limit_for_children(|| lent(max_address_bytes, || command.spawn())).ok()
}

fn process_id_of(child: &Child) -> Option<Pid> {
    i32::try_from(child.id()).ok().map(Pid::from_raw)
}

impl Runs {
    pub fn start(workspace: &Workspace, files: &[LintedFile]) -> Option<Self> {
        let started_at = Instant::now();
        let (linters, children): (Vec<Linter>, Vec<Child>) = Linter::ALL.into_iter().filter_map(|linter| Some((linter, started_linter(linter, workspace, files)?))).unzip();
        let still_running = Arc::new(Mutex::new(children.iter().filter_map(process_id_of).collect::<Vec<Pid>>()));
        let watched_processes = Arc::clone(&still_running);
        let (all_done, are_all_done) = sync_channel(1);
        let watched = std::thread::Builder::new().spawn(move || {
            for mut child in children {
                let ended = process_id_of(&child);
                child.wait().ok()?;
                watched_processes.lock().unwrap_or_else(PoisonError::into_inner).retain(|process_id| Some(*process_id) != ended);
            }
            all_done.send(()).ok()
        });
        watched.ok().map(|_| Self { linters, still_running, are_all_done, started_at })
    }

    pub fn finished(self, workspace: &Workspace) -> Vec<(Linter, String)> {
        if self.are_all_done.recv_timeout(ANSWER_DEADLINE.saturating_sub(self.started_at.elapsed())).is_err() {
            for process_id in self.still_running.lock().unwrap_or_else(PoisonError::into_inner).iter() {
                kill(*process_id, Signal::SIGKILL).unwrap_or_default();
            }
        }
        self.linters.iter().filter_map(|linter| Some((*linter, workspace.output_of(*linter)?))).collect()
    }
}
