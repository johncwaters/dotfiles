use crate::language::Language;
use crate::pattern::Pattern;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Header {
    Parenthesised,
    Until(char),
    ShellCommand,
}

pub struct TimerSyntax {
    pub timers: Option<Pattern>,
    pub imported_timers: Option<(Pattern, Pattern)>,
    pub sleeps: Option<Pattern>,
    pub loops: Option<(Pattern, Header)>,
    pub is_script: bool,
}

const NO_TIMERS: TimerSyntax = TimerSyntax { timers: None, imported_timers: None, sleeps: None, loops: None, is_script: false };

static SCRIPT: TimerSyntax = TimerSyntax {
    timers: Some(Pattern::new(r"(?<![\w$.])(?:(?:window|globalThis|global|self|timers|timersPromises)\.)?set(?:Timeout|Interval)\s*(?:<[^<>()]*>)?\(")),
    sleeps: Some(Pattern::new(r"(?<![\w$])(?:sleep|waitForTimeout|cy\.wait|scheduler\.wait|delay)\(|\bawait\s+(?!(?:window|globalThis|global|self|timers|timersPromises)\.)\w+\.setTimeout\(")),
    loops: Some((Pattern::new(r"\b(?:while|for)\b"), Header::Parenthesised)),
    is_script: true,
    ..NO_TIMERS
};
static SHELL: TimerSyntax = TimerSyntax { loops: Some((Pattern::new(r"(?<![\w$-])(?:while|until|for)(?=[ \t])"), Header::ShellCommand)), ..NO_TIMERS };
static RUBY: TimerSyntax = TimerSyntax {
    sleeps: Some(Pattern::new(concat!(
        r"(?<![\w.:@$/])(?<!%[(\[{|<])(?<!%\w[(\[{|<])(?<!def )(?:Kernel(?:\.|::))?sleep",
        r"(?:\(|[ \t]+((?:\.?\d|[A-Z(])(?:[^\n;#}](?!(?:if|unless|while|until|end|and|or|rescue)\b))*))",
    ))),
    ..NO_TIMERS
};
static PYTHON: TimerSyntax = TimerSyntax {
    timers: Some(Pattern::new(r"\bthreading\.Timer\(|\.call_(?:later|at)\(")),
    imported_timers: Some((Pattern::new(r"(?m)^[ \t]*from[ \t]+threading[ \t]+import\b[^\n]*\bTimer\b"), Pattern::new(r"(?<![\w.])Timer\("))),
    sleeps: Some(Pattern::new(r"(?<!def )\bsleep\(")),
    loops: Some((Pattern::new(r"\bwhile\b"), Header::Until(':'))),
    ..NO_TIMERS
};
static RUST: TimerSyntax = TimerSyntax {
    timers: Some(Pattern::new(r"\btime::interval(?:_at)?\(|(?<![\w.:])interval(?:_at)?\((?=\s*(?:\w+::)*Duration::)")),
    sleeps: Some(Pattern::new(r"(?<!fn )\bsleep(?:_until)?\(")),
    loops: Some((Pattern::new(r"\bwhile\b"), Header::Until('{'))),
    ..NO_TIMERS
};
static GO: TimerSyntax = TimerSyntax {
    timers: Some(Pattern::new(r"\btime\.(?:AfterFunc|NewTicker|Tick)\s*\(")),
    sleeps: Some(Pattern::new(r"\btime\.(?:Sleep|NewTimer)\s*\(|<-time\.After\s*\(")),
    loops: Some((Pattern::new(r"\bfor\b"), Header::Until('{'))),
    ..NO_TIMERS
};
static DART: TimerSyntax = TimerSyntax {
    timers: Some(Pattern::new(r"(?<![\w.])(?:async\.)?Timer(?:\.periodic)?\(")),
    sleeps: Some(Pattern::new(r"\bFuture(?:<[^<>()]*>)?\.delayed\(|(?<![\w.])sleep\(")),
    loops: Some((Pattern::new(r"\b(?:while|for)\b"), Header::Parenthesised)),
    ..NO_TIMERS
};
static KOTLIN: TimerSyntax = TimerSyntax {
    sleeps: Some(Pattern::new(r"\b(?:Thread|TimeUnit\.\w+)\.sleep\(|(?<![\w.])(?<!fun )delay\(")),
    loops: Some((Pattern::new(r"\b(?:while|for)\b"), Header::Parenthesised)),
    ..NO_TIMERS
};
static SWIFT: TimerSyntax = TimerSyntax {
    timers: Some(Pattern::new(r"\bTimer\.(?:scheduledTimer|publish)\(|\.asyncAfter\(")),
    sleeps: Some(Pattern::new(r"\b(?:Thread|Task)\.sleep\(")),
    loops: Some((Pattern::new(r"\b(?:while|for)\b"), Header::Until('{'))),
    ..NO_TIMERS
};
static GDSCRIPT: TimerSyntax = TimerSyntax {
    timers: Some(Pattern::new(r"\bcreate_timer\(|\bTimer\.new\(")),
    sleeps: Some(Pattern::new(r"\bOS\.delay_[mu]sec\(")),
    loops: Some((Pattern::new(r"\bwhile\b"), Header::Until(':'))),
    ..NO_TIMERS
};
static BRACED: TimerSyntax = TimerSyntax {
    sleeps: Some(Pattern::new(r"\b(?:Thread|TimeUnit\.\w+)\.[sS]leep\(|\bTask\.Delay\(|(?<![\w.:])(?<!int )u?sleep\(|\bsleep_for\(")),
    loops: Some((Pattern::new(r"\b(?:while|for)\b"), Header::Parenthesised)),
    ..NO_TIMERS
};

pub fn syntax_of(language: Language) -> Option<&'static TimerSyntax> {
    match language {
        Language::TypeScript | Language::Tsx => Some(&SCRIPT),
        Language::Shell | Language::WorkflowStep => Some(&SHELL),
        Language::Ruby => Some(&RUBY),
        Language::Python => Some(&PYTHON),
        Language::Rust => Some(&RUST),
        Language::Go => Some(&GO),
        Language::Dart => Some(&DART),
        Language::Kotlin => Some(&KOTLIN),
        Language::Swift => Some(&SWIFT),
        Language::GdScript => Some(&GDSCRIPT),
        Language::Java | Language::CSharp | Language::C => Some(&BRACED),
        _ => None,
    }
}
