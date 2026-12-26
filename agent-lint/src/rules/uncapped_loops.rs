mod bounds;
mod busy;
mod elsewhere;
mod facts;
mod finite_stores;
mod helpers;
mod paging;
mod replies;
mod retries;
mod samples;
mod syntax;

use crate::file_kind::FileKind;
use crate::language::Language::{Python, Rust, Tsx, TypeScript};
use crate::rule::{Check, Counted, Counting, Rule, Stage};
use crate::source::syntax::SyntaxTree;
use elsewhere::ChangesElsewhere;
use facts::LoopFacts;
use helpers::Helpers;
use std::cell::LazyCell;
use syntax::LoopSyntax;

pub const UNCAPPED_LOOPS: Rule = Rule {
    id: "no-uncapped-loops",
    stage: Stage::Write,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated],
    counted: Counted { one: "loop only the other side can end", many: "loops only the other side can end" },
    why: "it runs for as long as the call keeps failing or the reply keeps naming a next page, so one bad answer hangs the program",
    instead: "count the turns and stop at a cap, in the header or in a guard that throws or returns",
    checks: &[
        Check::Tree { languages: &[TypeScript, Tsx], offsets: |tree| uncapped_loops_in(tree, &syntax::SCRIPT) },
        Check::Tree { languages: &[Python], offsets: |tree| uncapped_loops_in(tree, &syntax::PYTHON) },
        Check::Tree { languages: &[Rust], offsets: |tree| uncapped_loops_in(tree, &syntax::RUST) },
    ],
    rewrites: samples::REWRITES,
    passing: samples::PASSING,
};

const MAX_LOOPS_AROUND: usize = 8;

fn uncapped_loops_in<'tree>(tree: &'tree SyntaxTree<'tree>, syntax: &'static LoopSyntax) -> Vec<usize> {
    let mut open_loop_ends: Vec<usize> = Vec::new();
    let mut offsets = Vec::new();
    let helpers = Helpers::read_in(tree, syntax);
    let changes_elsewhere = LazyCell::new(|| ChangesElsewhere::read_in(tree, syntax));
    for place in tree.places().filter(|place| syntax.condition_loops.contains(&place.kind())) {
        while open_loop_ends.pop_if(|end| *end <= place.start()).is_some() {}
        open_loop_ends.push(place.range().end);
        if open_loop_ends.len() > MAX_LOOPS_AROUND {
            continue;
        }
        let Some(facts) = LoopFacts::of(syntax, place, &helpers) else {
            continue;
        };
        let loop_bounds = bounds::Bounds::of(&facts, replies::Replies::default());
        let is_uncapped = retries::ends_only_when_its_try_succeeds(&facts)
            || paging::ends_only_by_a_reply(&facts)
            || busy::asks_again_in_its_condition(&facts)
            || loop_bounds.has_broken_header_cap()
            || loop_bounds.has_broken_guard_cap();
        let is_ended_elsewhere = || changes_elsewhere.may_end(&place.range(), syntax.names_read_in(facts.condition));
        offsets.extend((is_uncapped && !is_ended_elsewhere()).then_some(place.start()));
    }
    offsets
}
