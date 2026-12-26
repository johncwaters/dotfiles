#[derive(Default)]
pub struct Hunk {
    pub context: Option<String>,
    pub old_lines: Vec<String>,
    pub new_lines: Vec<String>,
    pub is_at_end: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    Add,
    Update,
    Delete,
}

pub struct FilePatch {
    pub operation: Operation,
    pub read_path: String,
    pub written_path: String,
    pub hunks: Vec<Hunk>,
}

const HEADERS: [(&str, Operation); 3] = [("*** Add File: ", Operation::Add), ("*** Update File: ", Operation::Update), ("*** Delete File: ", Operation::Delete)];
const HEREDOC_OPENERS: [&str; 3] = ["<<EOF", "<<'EOF'", "<<\"EOF\""];
const MAX_PATCH_BYTES: usize = 2 * 1024 * 1024;
const MAX_APPLIED_BYTES: usize = 1024 * 1024;
const MAX_LINE_COMPARISONS: usize = 2_000_000;
const LINE_READINGS: [fn(&str, &str) -> bool; 4] =
    [|line, wanted| line == wanted, |line, wanted| line.trim_end() == wanted.trim_end(), |line, wanted| line.trim() == wanted.trim(), |line, wanted| plain_letters(line).eq(plain_letters(wanted))];

fn plain_letters(line: &str) -> impl Iterator<Item = char> {
    line.trim().chars().map(|letter| match letter {
        '\u{2010}'..='\u{2015}' | '\u{2212}' => '-',
        '\u{2018}'..='\u{201B}' => '\'',
        '\u{201C}'..='\u{201F}' => '"',
        '\u{00A0}' | '\u{2002}'..='\u{200A}' | '\u{202F}' | '\u{205F}' | '\u{3000}' => ' ',
        _ => letter,
    })
}

fn opened_file(line: &str) -> Option<FilePatch> {
    let (file_path, operation) = HEADERS.iter().find_map(|(header, operation)| Some((line.strip_prefix(header)?, *operation)))?;
    Some(FilePatch { operation, read_path: file_path.to_owned(), written_path: file_path.to_owned(), hunks: Vec::new() })
}

impl FilePatch {
    fn moves_to(&mut self, moved_path: &str) -> Option<()> {
        let can_move = self.written_path == self.read_path && self.hunks.is_empty();
        self.written_path = moved_path.to_owned();
        can_move.then_some(())
    }

    fn ends(&mut self) {
        if let Some(hunk) = self.hunks.last_mut() {
            hunk.is_at_end = true;
        }
    }

    fn opens_hunk(&mut self, context: &str) -> Option<()> {
        self.hunks.push(Hunk { context: context.strip_prefix(' ').map(str::to_owned), ..Hunk::default() });
        (context.is_empty() || context.starts_with(' ')).then_some(())
    }

    fn adds_line(&mut self, line: &str) -> Option<()> {
        let added_line = line.strip_prefix('+')?.to_owned();
        if self.hunks.is_empty() {
            self.hunks.push(Hunk::default());
        }
        self.hunks.last_mut()?.new_lines.push(added_line);
        Some(())
    }

    fn takes_text(&mut self, line: &str) -> Option<()> {
        let marker = line.chars().next().unwrap_or(' ');
        let text = line.get(1..).unwrap_or_default().to_owned();
        if self.hunks.is_empty() {
            self.hunks.push(Hunk::default());
        }
        let hunk = self.hunks.last_mut()?;
        match marker {
            '+' => hunk.new_lines.push(text),
            '-' => hunk.old_lines.push(text),
            ' ' => {
                hunk.old_lines.push(text.clone());
                hunk.new_lines.push(text);
            }
            _ => return None,
        }
        Some(())
    }

    fn updates_with(&mut self, line: &str) -> Option<()> {
        let marker_line = line.trim_end();
        if let Some(context) = marker_line.strip_prefix("@@") {
            return self.opens_hunk(context);
        }
        if self.hunks.last().is_some_and(|hunk| hunk.is_at_end) {
            return marker_line.is_empty().then_some(());
        }
        if let Some(moved_path) = marker_line.strip_prefix("*** Move to: ") {
            return self.moves_to(moved_path);
        }
        if marker_line == "*** End of File" {
            self.ends();
            return Some(());
        }
        self.takes_text(line)
    }

    fn takes(&mut self, line: &str) -> Option<()> {
        match self.operation {
            Operation::Add => self.adds_line(line),
            Operation::Update => self.updates_with(line),
            Operation::Delete => None,
        }
    }

    pub fn applied_to(&self, original: &str, matcher: &mut Matcher) -> Option<String> {
        let mut lines: Vec<String> = original.split('\n').map(str::to_owned).collect();
        if lines.last().is_some_and(String::is_empty) {
            lines.pop();
        }
        let mut splices = Vec::new();
        let mut searched_from = 0;
        for hunk in &self.hunks {
            if let Some(context) = &hunk.context {
                searched_from = matcher.position_of(&lines, std::slice::from_ref(context), searched_from, false)? + 1;
            }
            let splice = hunk.located_in(&lines, searched_from, matcher)?;
            if !hunk.old_lines.is_empty() {
                searched_from = splice.start + splice.old_count;
            }
            splices.push(splice);
        }
        splices.sort_by_key(|splice| splice.start);
        assembled(&lines, &splices)
    }
}

fn append_lines(output: &mut String, added: &[String]) -> Option<()> {
    for line in added {
        let next_len = output.len().saturating_add(line.len()).saturating_add(1);
        if next_len > MAX_APPLIED_BYTES {
            return None;
        }
        output.push_str(line);
        output.push('\n');
    }
    Some(())
}

fn assembled(lines: &[String], splices: &[Splice<'_>]) -> Option<String> {
    let mut rebuilt = String::new();
    let mut cursor = 0usize;
    for splice in splices {
        let start = splice.start.min(lines.len());
        if start < cursor {
            return None;
        }
        append_lines(&mut rebuilt, &lines[cursor..start])?;
        append_lines(&mut rebuilt, splice.new_lines)?;
        cursor = (start + splice.old_count).min(lines.len());
    }
    append_lines(&mut rebuilt, &lines[cursor..])?;
    Some(rebuilt)
}

pub(crate) struct Matcher {
    comparisons_left: usize,
}

enum MatchOutcome {
    Matched,
    Missed,
    Exhausted,
}

impl Matcher {
    pub(crate) fn new() -> Self {
        Self { comparisons_left: MAX_LINE_COMPARISONS }
    }
    fn compares_equal(&mut self, line: &str, wanted: &str, reads_the_same: fn(&str, &str) -> bool) -> MatchOutcome {
        if self.comparisons_left == 0 {
            return MatchOutcome::Exhausted;
        }
        self.comparisons_left -= 1;
        if reads_the_same(line, wanted) { MatchOutcome::Matched } else { MatchOutcome::Missed }
    }

    fn matches_at(&mut self, lines: &[String], wanted: &[String], start: usize, reads_the_same: fn(&str, &str) -> bool) -> MatchOutcome {
        let Some(last_offset) = wanted.len().checked_sub(1) else {
            return MatchOutcome::Matched;
        };
        match self.compares_equal(&lines[start + last_offset], &wanted[last_offset], reads_the_same) {
            MatchOutcome::Matched => {}
            other => return other,
        }
        for (old, line) in wanted[..last_offset].iter().zip(&lines[start..]) {
            match self.compares_equal(line, old, reads_the_same) {
                MatchOutcome::Matched => {}
                other => return other,
            }
        }
        MatchOutcome::Matched
    }

    fn find_with(&mut self, lines: &[String], wanted: &[String], range: std::ops::RangeInclusive<usize>, reads_the_same: fn(&str, &str) -> bool) -> Result<Option<usize>, ()> {
        for start in range {
            match self.matches_at(lines, wanted, start, reads_the_same) {
                MatchOutcome::Matched => return Ok(Some(start)),
                MatchOutcome::Missed => {}
                MatchOutcome::Exhausted => return Err(()),
            }
        }
        Ok(None)
    }

    fn position_of(&mut self, lines: &[String], wanted: &[String], from: usize, is_at_end: bool) -> Option<usize> {
        let last_start = lines.len().checked_sub(wanted.len())?;
        let first_start = if is_at_end { last_start } else { from };
        for reads_the_same in LINE_READINGS {
            if let Some(found) = self.find_with(lines, wanted, first_start..=last_start, reads_the_same).ok()? {
                return Some(found);
            }
        }
        None
    }
}

struct Splice<'patch> {
    start: usize,
    old_count: usize,
    new_lines: &'patch [String],
}

fn without_blank_end(lines: &[String]) -> &[String] {
    lines.split_last().filter(|(last, _)| last.is_empty()).map_or(lines, |(_, earlier)| earlier)
}

impl Hunk {
    fn located_in(&self, lines: &[String], searched_from: usize, matcher: &mut Matcher) -> Option<Splice<'_>> {
        if self.old_lines.is_empty() {
            return Some(Splice { start: lines.len(), old_count: 0, new_lines: &self.new_lines });
        }
        if let Some(start) = matcher.position_of(lines, &self.old_lines, searched_from, self.is_at_end) {
            return Some(Splice { start, old_count: self.old_lines.len(), new_lines: &self.new_lines });
        }
        let old_lines = without_blank_end(&self.old_lines);
        if old_lines.len() == self.old_lines.len() {
            return None;
        }
        let start = if old_lines.is_empty() { searched_from } else { matcher.position_of(lines, old_lines, searched_from, self.is_at_end)? };
        Some(Splice { start, old_count: old_lines.len(), new_lines: without_blank_end(&self.new_lines) })
    }
}

pub fn file_patches(patch_text: &str) -> Option<Vec<FilePatch>> {
    if patch_text.len() > MAX_PATCH_BYTES {
        return None;
    }
    let mut lines: Vec<&str> = patch_text.trim().lines().collect();
    let is_heredoc = lines.first().is_some_and(|first| HEREDOC_OPENERS.contains(first)) && lines.last().is_some_and(|last| last.ends_with("EOF"));
    if is_heredoc && lines.len() > 1 {
        lines = lines[1..lines.len() - 1].to_vec();
    }
    let [first, body @ .., last] = lines.as_slice() else {
        return None;
    };
    if first.trim() != "*** Begin Patch" || last.trim() != "*** End Patch" {
        return None;
    }
    let mut patches: Vec<FilePatch> = Vec::new();
    for line in body {
        let is_updating = patches.last().is_some_and(|open| open.operation == Operation::Update);
        let marker_line = if is_updating { line.trim_end() } else { line.trim() };
        if let Some(file_patch) = opened_file(marker_line) {
            patches.push(file_patch);
            continue;
        }
        if patches.is_empty() && marker_line.starts_with("*** Environment ID: ") {
            continue;
        }
        patches.last_mut()?.takes(line)?;
    }
    Some(patches)
}
