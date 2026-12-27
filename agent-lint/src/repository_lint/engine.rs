use crate::deadline;
use crate::linters::Linter;
use crate::memory::{lent, uncapped, with_a_processor_limit_for_children};
use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use std::cell::Cell;
use std::fs::File;
use std::num::NonZero;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::{Receiver, sync_channel};
use std::time::{Duration, Instant};

const MAX_ANSWER_BYTES: u64 = 128 * 1024 * 1024;

pub struct Bench<'folder> {
    work_folder: &'folder Path,
    deadline: Duration,
    max_processor_seconds: u64,
    run_count: Cell<usize>,
}

pub enum Silence {
    CannotJudge(String),
    Crashed(String),
    Fatal(String),
}

pub struct Running {
    linter: Linter,
    process_id: i32,
    has_ended: Receiver<Option<ExitStatus>>,
    reaped: bool,
    must_end_at: Instant,
    answer_path: PathBuf,
    complaint_path: PathBuf,
}

fn crashed(failure: &std::io::Error) -> Silence {
    Silence::Crashed(failure.to_string())
}

fn parent_by_process() -> Vec<(i32, i32)> {
    let listed = uncapped(|| Command::new("ps").args(["-Ao", "pid=,ppid="]).output()).map(|finished| String::from_utf8_lossy(&finished.stdout).into_owned()).unwrap_or_default();
    let ids = |row: &str| -> Option<(i32, i32)> {
        let (process_id, parent_id) = row.trim().split_once(' ')?;
        Some((process_id.parse().ok()?, parent_id.trim().parse().ok()?))
    };
    listed.lines().filter_map(ids).collect()
}

pub(crate) fn kill_with_descendants(process_id: i32) {
    let mut left = parent_by_process();
    let mut family = vec![process_id];
    let mut next = 0;
    while next < family.len() {
        let parent = family[next];
        family.extend(left.extract_if(.., |(_, parent_id)| *parent_id == parent).map(|(child_id, _)| child_id));
        next += 1;
    }
    for member in family {
        kill(Pid::from_raw(member), Signal::SIGKILL).unwrap_or_default();
    }
}

pub fn first_words_of(complaint: &str) -> String {
    let trimmed = complaint.trim();
    let line = if trimmed.starts_with("Traceback") { trimmed.lines().last() } else { trimmed.lines().next() };
    line.unwrap_or("it gave no answer").to_owned()
}

fn is_expected_exit(linter: Linter, code: i32, requires_success: bool) -> bool {
    if requires_success {
        return code == 0;
    }
    match linter {
        Linter::Oxlint | Linter::Ruff | Linter::RepositoryRuff | Linter::Biome | Linter::ShellCheck => matches!(code, 0 | 1),
        Linter::PythonScopes | Linter::ImportCircles => code == 0,
        Linter::Ty => matches!(code, 0..=2),
        Linter::Clippy => matches!(code, 0 | 101),
    }
}

impl<'folder> Bench<'folder> {
    pub fn new(work_folder: &'folder Path, deadline: Duration) -> Self {
        let cores = std::thread::available_parallelism().map_or(1, NonZero::get);
        let processor_seconds_before_the_deadline = deadline.as_secs() * u64::try_from(cores).unwrap_or(1);
        Self { work_folder, deadline, max_processor_seconds: processor_seconds_before_the_deadline, run_count: Cell::new(0) }
    }

    pub fn start(&self, linter: Linter, mut command: Command) -> Result<Running, Silence> {
        if deadline::is_expired() {
            return Err(Silence::CannotJudge("it took too long".to_owned()));
        }
        let run_number = self.run_count.replace(self.run_count.get() + 1);
        let [answer_path, complaint_path] = ["out", "err"].map(|kind| self.work_folder.join(format!("run-{run_number}.{kind}")));
        let answers = File::create(&answer_path).map_err(|failure| crashed(&failure))?;
        let complaints = File::create(&complaint_path).map_err(|failure| crashed(&failure))?;
        command.stdin(Stdio::null()).stdout(answers).stderr(complaints);
        let spawned = with_a_processor_limit_for_children(self.max_processor_seconds, || lent(linter.max_address_bytes(), || command.spawn()));
        let mut child = spawned.map_err(|failure| crashed(&failure))?;
        let process_id = i32::try_from(child.id()).map_err(|failure| Silence::Crashed(failure.to_string()))?;
        let (ending, has_ended) = sync_channel(1);
        std::thread::Builder::new().spawn(move || ending.send(child.wait().ok()).is_ok()).map_err(|failure| crashed(&failure))?;
        Ok(Running { linter, process_id, has_ended, reaped: false, must_end_at: deadline::clamped(self.deadline), answer_path, complaint_path })
    }
}

impl Running {
    pub fn complaint_path(&self) -> &Path {
        &self.complaint_path
    }

    fn stderr_text(&self) -> Result<String, Silence> {
        let bytes = std::fs::read(&self.complaint_path).map_err(|failure| crashed(&failure))?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    fn complaint_or(&self, fallback: String) -> Result<String, Silence> {
        let text = self.stderr_text()?;
        if text.trim().is_empty() { Ok(fallback) } else { Ok(text) }
    }

    fn finish(mut self, requires_success: bool) -> Result<String, Silence> {
        let Ok(status) = self.has_ended.recv_timeout(self.must_end_at.saturating_duration_since(Instant::now())) else {
            kill_with_descendants(self.process_id);
            self.reaped = true;
            return Err(Silence::CannotJudge("it took too long".to_owned()));
        };
        self.reaped = true;
        let size = self.answer_path.metadata().map_err(|failure| crashed(&failure))?.len();
        if size > MAX_ANSWER_BYTES {
            return Err(Silence::Fatal(format!("its answer is {size} bytes long")));
        }
        let Some(exit) = status else {
            return Err(Silence::Fatal("its exit status was lost".to_owned()));
        };
        let Some(code) = exit.code() else {
            let reason = format!("killed by signal {}", exit.signal().unwrap_or_default());
            let stderr = self.stderr_text()?;
            let words = if stderr.trim().is_empty() { reason } else { format!("{reason}: {}", first_words_of(&stderr)) };
            return Err(Silence::Fatal(words));
        };
        if !is_expected_exit(self.linter, code, requires_success) {
            return Err(Silence::Crashed(self.complaint_or(format!("exited with status {code}"))?));
        }
        let answer = std::fs::read_to_string(&self.answer_path).map_err(|failure| crashed(&failure))?;
        if answer.trim().is_empty() {
            return Err(Silence::Crashed(self.complaint_or("it gave no answer".to_owned())?));
        }
        Ok(answer)
    }

    pub fn answer(self) -> Result<String, Silence> {
        self.finish(false)
    }

    pub fn answer_requiring_success(self) -> Result<String, Silence> {
        self.finish(true)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if !self.reaped {
            kill_with_descendants(self.process_id);
        }
    }
}
