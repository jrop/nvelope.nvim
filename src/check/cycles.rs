//! Finds modules that load each other. Lua reports a loop when a module requires one that is
//! still loading. A `require` in a function runs later, so it does not count.
use super::disable;
use super::finding::Finding;
use super::program::{File, constant};
use super::Checker;
use crate::check::Uses;
use crate::literal::Key;
use crate::parser::{Kind, Next, NodeId, Visit};
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;

/// A `require` that runs while its own file loads.
struct Load {
    call: NodeId,
    /// The module as the call names it, and its file.
    module: String,
    path: String,
}

impl Checker {
    fn loads(&self, file: &File) -> Vec<Load> {
        let tree = file.tree();
        let operations = file.learned.operations.borrow();
        let mut out = Vec::new();
        tree.visit(tree.root, |visit, node, _| {
            let kind = tree.kind(node);
            if matches!(kind, Kind::FunctionBody { .. } | Kind::Arrow { .. }) {
                return Next::Skip;
            }
            if visit == Visit::Enter
                && let Kind::Call { arguments, .. } = kind
                && operations.get(&node).is_some_and(|name| name == "require")
                && let Some(Key::String(module)) = arguments.items.first().and_then(|first| constant(tree, *first))
                && let module = String::from_utf8_lossy(&module).into_owned()
                && let Some(path) = self.find_module(&module)
            {
                out.push(Load { call: node, module, path });
            }
            Next::Go
        });
        out
    }

    /// The `require` calls that end where they started.
    pub(super) fn require_cycles(&self, own: &[Rc<File>], uses: &mut HashMap<u32, Uses>) -> Vec<Finding> {
        const CODE: &str = "require-cycle";
        let readable = own.iter().filter(|file| file.tree().errors.is_empty());
        let loads: HashMap<&str, Vec<Load>> = readable.map(|file| (&*file.path, self.loads(file))).collect();
        let mut out = Vec::new();
        for file in own {
            for load in loads.get(&*file.path).into_iter().flatten() {
                let Some(way) = way_back(&loads, load, &file.path) else { continue };
                let span = file.tree().span(load.call);
                let used = uses.get_mut(&file.id).expect("each file has its uses");
                if disable::hides(&file.disables, span.line, CODE, used) {
                    continue;
                }
                let start = way.last().expect("a way back names each module on it");
                let way = way.join("` → `");
                out.push(Finding {
                    path: file.path.clone(),
                    span,
                    code: CODE,
                    message: format!("these modules load each other: `{start}` → `{way}`"),
                    fix: None,
                });
            }
        }
        out
    }
}

/// The modules on the shortest way from `first` to the file at `goal`, both included.
fn way_back<'a>(loads: &'a HashMap<&str, Vec<Load>>, first: &'a Load, goal: &str) -> Option<Vec<&'a str>> {
    let mut ways = VecDeque::from([(first, vec![&*first.module])]);
    let mut seen = HashSet::new();
    while let Some((load, way)) = ways.pop_front() {
        if load.path == goal {
            return Some(way);
        }
        if !seen.insert(&*load.path) {
            continue;
        }
        for next in loads.get(&*load.path).into_iter().flatten() {
            ways.push_back((next, [&way[..], &[&next.module]].concat()));
        }
    }
    None
}
