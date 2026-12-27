//! Turns the source of one module into what a build of it holds.
mod dead_code;
mod define;
mod embed;
mod fold;
mod link;
pub mod requires;

use crate::literal::Fields;
use crate::parser::{Kind, Next, Node, NodeId, Span, Tree, Visit, lower, parse, parse_syntax};
use crate::{Error, Result, bail};
use requires::Requires;
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

pub use fold::constant_module;

/// What a build knows that a pass needs.
pub struct Build<'a> {
    /// The key that a link to each module names, by module id.
    pub keys_by_id: HashMap<String, String>,
    /// The Lua expression that replaces each global name or dotted path.
    pub define: &'a BTreeMap<String, String>,
    /// The directory that the paths of embedded files are relative to.
    pub asset_root: &'a Path,
    /// The table that each constant module returns, by module id.
    pub constants: HashMap<String, Fields>,
}

/// The source of a module, with its links to other modules apart from its text. So
/// each reader writes a link in its own form, such as a call of a function in a
/// bundle or a `require` of a vendored file, and no text can look like one.
pub type LinkedText = Vec<Part>;

#[derive(Clone, Debug)]
pub enum Part {
    Text(Vec<u8>),
    /// A call that loads the module `key`, with the arguments `"<id>"` or `...`.
    Link { key: String, arguments: String },
}

/// Writes each link as the call that `write` makes of its key and arguments.
pub fn render(text: &LinkedText, write: impl Fn(&str, &str) -> String) -> Vec<u8> {
    let mut out = Vec::new();
    for part in text {
        match part {
            Part::Text(text) => out.extend_from_slice(text),
            Part::Link { key, arguments } => out.extend_from_slice(write(key, arguments).as_bytes()),
        }
    }
    out
}

struct Replacement {
    span: Span,
    text: Vec<u8>,
}

/// The tree that a pass reads, with what several passes ask of it.
struct Module<'a> {
    tree: &'a Tree,
    /// Names the module in an error.
    path: &'a str,
    build: &'a Build<'a>,
    parents: OnceCell<Vec<Option<NodeId>>>,
    requires: OnceCell<Requires<'a>>,
}

type Pass = fn(&Module) -> Result<Vec<Replacement>>;

/// Each pass sees the source that the pass before it made.
///
/// 1. `define` runs first, so the removal of dead code sees the literals that it
///    inserts, and a value that contains a `require` is still linked.
/// 2. Constant modules fold before the removal of dead code, so a branch that
///    `build.mode` decides disappears.
/// 3. Files are embedded after it, so a call in a removed branch embeds nothing.
const PASSES: [Pass; 4] = [define::pass, fold::pass, dead_code::pass, embed::pass];

impl<'a> Module<'a> {
    fn parent(&self, node: NodeId) -> Option<NodeId> {
        let parents = self.parents.get_or_init(|| {
            let mut parents = vec![None; self.tree.nodes.len()];
            self.tree.visit(self.tree.root, |_, node, parent| {
                parents[node.0 as usize] = parent;
                Next::Go
            });
            parents
        });
        parents[node.0 as usize]
    }

    fn requires(&self) -> &Requires<'a> {
        self.requires.get_or_init(|| Requires::new(self.tree))
    }

    fn fail<T>(&self, node: NodeId, message: impl std::fmt::Display) -> Result<T> {
        bail!("{}:{}: {message}", self.path, self.tree.span(node).line)
    }

    /// Whether an assignment changes `node`, or a field below it.
    fn is_assignment_target(&self, node: NodeId) -> bool {
        use crate::parser::Op::{Bracket, Dot};
        let (mut target, mut parent) = (node, self.parent(node));
        while let Some(above) = parent {
            match self.tree.kind(above) {
                Kind::Index { left, op: Dot | Bracket, .. } if *left == target => {
                    (target, parent) = (above, self.parent(above));
                }
                Kind::FunctionStatement { target: name, .. } => return *name == target,
                Kind::Assign { targets, .. } => return targets.items.contains(&target),
                Kind::CompoundAssign { target: name, .. } => return *name == target,
                _ => return false,
            }
        }
        false
    }

    /// Whether the statement at `start` follows one that no `;` ends.
    fn follows_unterminated_statement(&self, start: u32) -> bool {
        let is_empty = |node: NodeId| matches!(self.tree.kind(node), Kind::Empty { .. });
        self.tree.nodes.iter().any(|Node { kind, .. }| match kind {
            Kind::Block { body } => body
                .windows(2)
                .any(|pair| self.tree.span(pair[1]).start == start && !is_empty(pair[0])),
            _ => false,
        })
    }

    /// The text that replaces `span`, made safe wherever it lands. A build keeps the
    /// line numbers of every module, so the text gets the line breaks of the one that
    /// it replaces.
    fn placed(&self, Replacement { span, text }: &Replacement) -> Vec<u8> {
        let line_breaks = |text: &[u8]| text.iter().filter(|byte| **byte == b'\n').count();
        let missing = line_breaks(self.tree.text(*span)).checked_sub(line_breaks(text));
        // The missing line breaks go first: a break before an expression is always
        // valid, while one after it can split a call (`("x")\n(1)`).
        let padding = vec![b'\n'; missing.expect("no pass adds lines")];
        // A `(` at the start of a statement goes on with the expression above it. A `;`
        // ends that one first.
        let separator: &[u8] =
            if text.starts_with(b"(") && self.follows_unterminated_statement(span.start) { b";" } else { b"" };
        [separator, &padding, text].concat()
    }

    fn replaced(&self, mut replacements: Vec<Replacement>) -> Vec<u8> {
        replacements.sort_by_key(|replacement| replacement.span.start);
        let (mut out, mut copied) = (Vec::with_capacity(self.tree.source.len()), 0);
        for replacement in &replacements {
            let range = replacement.span.range();
            assert!(range.start >= copied, "overlapping replacements in {}", self.path);
            out.extend_from_slice(&self.tree.source[copied..range.start]);
            out.extend_from_slice(&self.placed(replacement));
            copied = range.end;
        }
        out.extend_from_slice(&self.tree.source[copied..]);
        out
    }
}

fn module<'a>(tree: &'a Tree, path: &'a str, build: &'a Build<'a>) -> Module<'a> {
    Module { tree, path, build, parents: OnceCell::new(), requires: OnceCell::new() }
}

fn check_syntax(tree: &Tree, path: &str) -> Result<()> {
    let Some(error) = tree.errors.first() else { return Ok(()) };
    let message = String::from_utf8_lossy(&error.message);
    bail!("syntax error in {path}: {path}:{}:{}: {message}", error.span.line, error.span.column)
}

/// The tree of the module in Lua 5.1.
pub fn lowered(source: &[u8], path: &str) -> Result<Tree> {
    let tree = parse(source);
    check_syntax(&tree, path)?;
    lower(tree).map_err(|error| {
        let message = String::from_utf8_lossy(&error.message).into_owned();
        Error(format!("{path}: cannot compile: {}:{}: {message}", error.span.line, error.span.column))
    })
}

/// The text of the module, and the ids of the modules that it loads. The modules are
/// linked after every pass, so a `require` in a removed branch is never linked.
pub fn run(source: &[u8], path: &str, build: &Build) -> Result<(LinkedText, BTreeSet<String>)> {
    let mut tree = lowered(source, path)?;
    for pass in PASSES {
        let module = module(&tree, path, build);
        let replacements = pass(&module)?;
        if replacements.is_empty() {
            continue;
        }
        let source = module.replaced(replacements);
        tree = parse_syntax(&source);
        // A pass that makes invalid Lua has a bug, and a failure here names the module.
        assert!(tree.errors.is_empty(), "a pass made invalid Lua in {path}");
    }
    let (text, links) = link::link(&module(&tree, path, build));
    let linked = render(&text, |_, arguments| format!("require({arguments})"));
    check_syntax(&parse(&linked), path)?;
    Ok((text, links))
}

/// Calls `on` with each node of the module, before its children.
fn each_node(tree: &Tree, mut on: impl FnMut(NodeId) -> Result<Next>) -> Result<()> {
    let mut failure = Ok(());
    tree.visit(tree.root, |visit, node, _| {
        if visit == Visit::Leave {
            return Next::Go;
        }
        on(node).unwrap_or_else(|error| {
            failure = Err(error);
            Next::Stop
        })
    });
    failure
}
