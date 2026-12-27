use super::grammar_gaps::text_the_grammar_reads;
use super::masked::MaskedText;
use super::tree_text;
use crate::deadline;
use crate::file_kind::{FileKind, FileKinds};
use crate::language::Language;
use crate::memory::peak_bytes;
use crate::rule::Check;
use std::cell::Cell;
use std::num::NonZeroU16;
use std::ops::{ControlFlow, Range};
use std::time::{Duration, Instant};
use tree_sitter::{Language as Grammar, Node, ParseOptions, ParseState, Parser, Tree, TreeCursor};

const MAX_PARSE_TIME: Duration = Duration::from_secs(3);
const MAX_PARSE_BYTES: u64 = 512 * 1024 * 1024;
const MAX_UNWRAP_DEPTH: usize = 24;
const DEADLINE_CHECK_STRIDE: usize = 1024;

pub struct SyntaxTree<'source> {
    pub text: &'source str,
    nodes: Vec<Node<'source>>,
    kind_ids: Vec<u16>,
    kind_names: Vec<&'source str>,
    parent_indexes: Vec<usize>,
    field_ids: Vec<Option<NonZeroU16>>,
    grammar: &'source Grammar,
    file_kinds: &'source FileKinds,
    deadline: Option<Instant>,
    timed_out: Cell<bool>,
}

#[derive(Clone, Copy)]
pub struct Place<'source> {
    tree: &'source SyntaxTree<'source>,
    index: usize,
}

impl PartialEq for Place<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.index == other.index && std::ptr::eq(self.tree, other.tree)
    }
}

fn climb_to_next_sibling(cursor: &mut TreeCursor, open_indexes: &mut Vec<usize>) -> bool {
    while !cursor.goto_next_sibling() {
        open_indexes.pop();
        if !cursor.goto_parent() {
            return false;
        }
    }
    true
}

fn kind_ids(grammar: &Grammar, node_kind: &str) -> [u16; 2] {
    [true, false].map(|is_named| grammar.id_for_node_kind(node_kind, is_named))
}

pub fn is_known_kind(grammar: &Grammar, node_kind: &str) -> bool {
    kind_ids(grammar, node_kind).iter().any(|kind_id| *kind_id != 0)
}

fn parsed_before(deadline: Instant, text: &str, grammar: &Grammar) -> Option<Tree> {
    if Instant::now() >= deadline {
        return None;
    }
    let mut parser = Parser::new();
    parser.set_language(grammar).ok()?;
    let allowed_peak_bytes = peak_bytes().max(MAX_PARSE_BYTES);
    let is_within_bounds = || Instant::now() < deadline && peak_bytes() <= allowed_peak_bytes;
    let mut stop_outside_bounds = |_: &ParseState| if is_within_bounds() { ControlFlow::Continue(()) } else { ControlFlow::Break(()) };
    let options = ParseOptions::new().progress_callback(&mut stop_outside_bounds);
    parser.parse_with_options(&mut |start, _| &text.as_bytes()[start..], None, Some(options))
}

impl<'source> SyntaxTree<'source> {
    pub fn read<Answer>(text: &str, grammar: &Grammar, file_kinds: &FileKinds, answer: impl for<'tree> FnOnce(&'tree SyntaxTree<'tree>) -> Answer) -> Option<Answer> {
        let shared_deadline = deadline::active();
        let parse_deadline = deadline::clamped(MAX_PARSE_TIME);
        let parsed = parsed_before(parse_deadline, text, grammar)?;
        let tree = SyntaxTree::walked(text, parsed.root_node(), grammar, file_kinds, shared_deadline)?;
        let readable = (!tree.has_timed_out()).then(|| text_the_grammar_reads(&tree)).flatten();
        if tree.has_timed_out() {
            return None;
        }
        if let Some(readable_text) = readable
            && let Some(parsed_again) = parsed_before(parse_deadline, &readable_text, grammar)
            && let Some(repaired) = SyntaxTree::walked(text, parsed_again.root_node(), grammar, file_kinds, shared_deadline)
        {
            let found = answer(&repaired);
            return (!repaired.has_timed_out()).then_some(found);
        }
        if tree.has_timed_out() {
            return None;
        }
        let found = answer(&tree);
        (!tree.has_timed_out()).then_some(found)
    }

    fn walked(text: &'source str, root: Node<'source>, grammar: &'source Grammar, file_kinds: &'source FileKinds, deadline: Option<Instant>) -> Option<Self> {
        let kind_names = (0..grammar.node_kind_count()).map(|id| u16::try_from(id).ok().and_then(|kind_id| grammar.node_kind_for_id(kind_id)).unwrap_or_default()).collect();
        let mut tree =
            Self { text, nodes: Vec::new(), kind_ids: Vec::new(), kind_names, parent_indexes: Vec::new(), field_ids: Vec::new(), grammar, file_kinds, deadline, timed_out: Cell::new(false) };
        let mut open_indexes = Vec::new();
        let mut cursor = root.walk();
        let mut has_more = true;
        while has_more {
            let index = tree.nodes.len();
            if tree.is_stopped_at(index) {
                return None;
            }
            let node = cursor.node();
            tree.kind_ids.push(node.kind_id());
            tree.nodes.push(node);
            tree.field_ids.push(cursor.field_id());
            tree.parent_indexes.push(open_indexes.last().copied().unwrap_or(index));
            if cursor.goto_first_child() {
                open_indexes.push(index);
                continue;
            }
            has_more = climb_to_next_sibling(&mut cursor, &mut open_indexes);
        }
        Some(tree)
    }

    pub fn has_timed_out(&self) -> bool {
        if self.timed_out.get() {
            return true;
        }
        let is_past_limit = self.deadline.is_some_and(|limit| Instant::now() >= limit);
        if is_past_limit {
            self.timed_out.set(true);
        }
        is_past_limit
    }

    fn is_stopped_at(&self, step: usize) -> bool {
        self.timed_out.get() || (step & (DEADLINE_CHECK_STRIDE - 1) == 0 && self.has_timed_out())
    }

    fn checks_by_kind_id(&self, checks: &[Option<&Check>]) -> Vec<Vec<usize>> {
        let mut checks_by_kind_id = vec![Vec::new(); self.grammar.node_kind_count()];
        for (check_index, check) in checks.iter().enumerate() {
            let Some(Check::Nodes { node_kinds, .. }) = check else {
                continue;
            };
            for kind_id in node_kinds.iter().flat_map(|node_kind| kind_ids(self.grammar, node_kind)).filter(|kind_id| *kind_id != 0) {
                checks_by_kind_id[usize::from(kind_id)].push(check_index);
            }
        }
        checks_by_kind_id
    }

    pub fn file_path(&self) -> &str {
        self.file_kinds.path()
    }

    pub fn is_a_file_of_any(&self, kinds: &[FileKind]) -> bool {
        self.file_kinds.include_any_of(kinds)
    }

    pub fn masked_text(&'source self, language: Language) -> MaskedText<'source> {
        MaskedText::of(self.text, tree_text::spans_in(self, language), language, self.file_kinds)
    }

    pub fn is_broken(&self) -> bool {
        self.nodes.first().is_some_and(Node::has_error)
    }

    pub fn places(&'source self) -> impl Iterator<Item = Place<'source>> {
        let mut index = 0usize;
        let node_count = self.nodes.len();
        std::iter::from_fn(move || {
            if index >= node_count || self.is_stopped_at(index) {
                return None;
            }
            let current = index;
            index += 1;
            Some(Place { tree: self, index: current })
        })
    }

    pub fn outermost_ranges_of(&'source self, node_kinds: &[&str]) -> Vec<Range<usize>> {
        let mut ranges: Vec<Range<usize>> = Vec::new();
        for range in self.places().filter(|place| node_kinds.contains(&place.kind())).map(Place::range) {
            if ranges.last().is_none_or(|earlier| earlier.end <= range.start) {
                ranges.push(range);
            }
        }
        ranges
    }

    pub fn offsets_by_check(&'source self, checks: &[Option<&Check>]) -> Vec<Vec<usize>> {
        let checks_by_kind_id = self.checks_by_kind_id(checks);
        let mut offsets_by_check: Vec<Vec<usize>> =
            checks.iter().map(|check| if self.has_timed_out() { Vec::new() } else { check.map_or_else(Vec::new, |known| known.offsets_in_tree(self)) }).collect();
        for (index, node) in self.nodes.iter().enumerate() {
            if self.is_stopped_at(index) {
                break;
            }
            let place = Place { tree: self, index };
            let interested = checks_by_kind_id.get(usize::from(self.kind_ids[index])).map(Vec::as_slice).unwrap_or_default();
            for check_index in interested.iter().filter(|check_index| checks[**check_index].is_some_and(|check| check.counts_place(place))) {
                offsets_by_check[*check_index].push(node.start_byte());
            }
        }
        offsets_by_check
    }
}

impl<'source> Place<'source> {
    fn node(self) -> Node<'source> {
        self.tree.nodes[self.index]
    }

    pub fn id(self) -> usize {
        self.index
    }

    pub fn is_in_a_file_of(self, kind: FileKind) -> bool {
        self.tree.file_kinds.include(kind)
    }

    pub fn kind(self) -> &'source str {
        let kind_id = self.tree.kind_ids[self.index];
        self.tree.kind_names.get(usize::from(kind_id)).copied().unwrap_or_else(|| self.node().kind())
    }

    pub fn start(self) -> usize {
        self.node().start_byte()
    }

    pub fn range(self) -> Range<usize> {
        self.node().byte_range()
    }

    pub fn text(self) -> &'source str {
        &self.tree.text[self.node().byte_range()]
    }

    pub fn text_before(self) -> &'source str {
        &self.tree.text[..self.start()]
    }

    pub fn parent(self) -> Option<Self> {
        let parent_index = self.tree.parent_indexes[self.index];
        (parent_index != self.index).then_some(Self { tree: self.tree, index: parent_index })
    }

    fn child_at(self, index: usize) -> Option<Self> {
        (self.tree.parent_indexes.get(index) == Some(&self.index)).then_some(Self { tree: self.tree, index })
    }

    pub fn next_sibling(self) -> Option<Self> {
        self.parent()?.child_at(self.index + self.node().descendant_count())
    }

    pub fn previous_sibling(self) -> Option<Self> {
        let parent = self.parent()?;
        let written_just_before = Self { tree: self.tree, index: self.index - 1 };
        std::iter::successors(Some(written_just_before), |place| place.parent()).take_while(|place| place.index > parent.index).last()
    }

    pub fn later_siblings(self) -> impl Iterator<Item = Self> {
        std::iter::successors(self.next_sibling(), |sibling| sibling.next_sibling())
    }

    pub fn children(self) -> impl Iterator<Item = Self> {
        std::iter::successors(self.first_child(), |child| child.next_sibling())
    }

    pub fn is_named(self) -> bool {
        self.node().is_named()
    }

    pub fn first_child(self) -> Option<Self> {
        self.child_at(self.index + 1)
    }

    pub fn within(self) -> impl Iterator<Item = Self> {
        let mut index = self.index;
        let end = self.index + self.node().descendant_count();
        let mut step = 0usize;
        std::iter::from_fn(move || {
            if index >= end || self.tree.is_stopped_at(step) {
                return None;
            }
            let current = index;
            index += 1;
            step += 1;
            Some(Self { tree: self.tree, index: current })
        })
    }

    pub fn is_field(self, field_name: &str) -> bool {
        self.tree.field_ids[self.index].and_then(|field_id| self.tree.grammar.field_name_for_id(field_id.get())) == Some(field_name)
    }

    pub fn field(self, field_name: &str) -> Option<Self> {
        self.children().find(|child| child.is_field(field_name))
    }

    pub fn operator(self) -> Option<&'source str> {
        self.field("operator").map(Self::text)
    }

    pub fn max_depth(self) -> usize {
        self.tree.nodes.len()
    }

    pub fn unwrap_kinds_bounded(self, wrapper_kinds: &[&str], ignored_kinds: &[&str], max_steps: usize) -> Self {
        let mut current = self;
        for _ in 0..max_steps {
            if !wrapper_kinds.contains(&current.kind()) {
                break;
            }
            let Some(inner) = current.children().find(|child| child.is_named() && !ignored_kinds.contains(&child.kind())) else {
                break;
            };
            current = inner;
        }
        current
    }

    pub fn unwrap_kinds_ignoring(self, wrapper_kinds: &[&str], ignored_kinds: &[&str]) -> Self {
        self.unwrap_kinds_bounded(wrapper_kinds, ignored_kinds, MAX_UNWRAP_DEPTH)
    }

    pub fn unwrap_kinds(self, wrapper_kinds: &[&str]) -> Self {
        self.unwrap_kinds_ignoring(wrapper_kinds, &[])
    }

    pub fn without_parens(self) -> Self {
        self.unwrap_kinds(&["parenthesized_expression"])
    }
}

pub fn has_syntax_errors(text: &str, grammar: &Grammar) -> bool {
    SyntaxTree::read(text, grammar, &FileKinds::unnamed(), |tree| tree.is_broken()).unwrap_or(true)
}
