use crate::memory::peak_bytes;
use crate::rule::Check;
use std::ops::ControlFlow;
use std::time::{Duration, Instant};
use tree_sitter::{Language as Grammar, Node, ParseOptions, ParseState, Parser, Tree, TreeCursor};

const MAX_PARSE_TIME: Duration = Duration::from_secs(3);
const MAX_PARSE_BYTES: u64 = 512 * 1024 * 1024;

pub struct SyntaxTree<'source> {
    pub text: &'source str,
    nodes: Vec<Node<'source>>,
    parent_indexes: Vec<usize>,
    grammar: &'source Grammar,
}

#[derive(Clone, Copy)]
pub struct Place<'source> {
    tree: &'source SyntaxTree<'source>,
    index: usize,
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

fn parsed_within_bounds(text: &str, grammar: &Grammar) -> Option<Tree> {
    let mut parser = Parser::new();
    parser.set_language(grammar).ok()?;
    let deadline = Instant::now() + MAX_PARSE_TIME;
    let allowed_peak_bytes = peak_bytes().max(MAX_PARSE_BYTES);
    let is_within_bounds = || Instant::now() < deadline && peak_bytes() <= allowed_peak_bytes;
    let mut stop_outside_bounds = |_: &ParseState| if is_within_bounds() { ControlFlow::Continue(()) } else { ControlFlow::Break(()) };
    let options = ParseOptions::new().progress_callback(&mut stop_outside_bounds);
    parser.parse_with_options(&mut |start, _| &text.as_bytes()[start..], None, Some(options))
}

impl<'source> SyntaxTree<'source> {
    pub fn read<Answer>(text: &str, grammar: &Grammar, answer: impl for<'tree> FnOnce(&'tree SyntaxTree<'tree>) -> Answer) -> Option<Answer> {
        let parsed = parsed_within_bounds(text, grammar)?;
        Some(answer(&SyntaxTree::walked(text, parsed.root_node(), grammar)))
    }

    fn walked(text: &'source str, root: Node<'source>, grammar: &'source Grammar) -> Self {
        let mut tree = Self { text, nodes: Vec::new(), parent_indexes: Vec::new(), grammar };
        let mut open_indexes = Vec::new();
        let mut cursor = root.walk();
        let mut has_more = true;
        while has_more {
            let index = tree.nodes.len();
            tree.nodes.push(cursor.node());
            tree.parent_indexes.push(open_indexes.last().copied().unwrap_or(index));
            if cursor.goto_first_child() {
                open_indexes.push(index);
                continue;
            }
            has_more = climb_to_next_sibling(&mut cursor, &mut open_indexes);
        }
        tree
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

    pub fn places(&'source self) -> impl Iterator<Item = Place<'source>> {
        (0..self.nodes.len()).map(|index| Place { tree: self, index })
    }

    pub fn offsets_by_check(&'source self, checks: &[Option<&Check>]) -> Vec<Vec<usize>> {
        let checks_by_kind_id = self.checks_by_kind_id(checks);
        let mut offsets_by_check = vec![Vec::new(); checks.len()];
        for (index, node) in self.nodes.iter().enumerate() {
            let place = Place { tree: self, index };
            let interested = checks_by_kind_id.get(usize::from(node.kind_id())).map(Vec::as_slice).unwrap_or_default();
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

    pub fn kind(self) -> &'source str {
        self.node().kind()
    }

    pub fn start(self) -> usize {
        self.node().start_byte()
    }

    pub fn text(self) -> &'source str {
        &self.tree.text[self.node().byte_range()]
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
        std::iter::successors(self.child_at(self.index + 1), |child| child.next_sibling())
    }

    pub fn is_named(self) -> bool {
        self.node().is_named()
    }

    pub fn field(self, field_name: &str) -> Option<Self> {
        let wanted = self.node().child_by_field_name(field_name)?;
        self.children().find(|child| child.node().id() == wanted.id())
    }
}

pub fn has_syntax_errors(text: &str, grammar: &Grammar) -> bool {
    SyntaxTree::read(text, grammar, |tree| tree.nodes.first().is_some_and(Node::has_error)).unwrap_or(true)
}
