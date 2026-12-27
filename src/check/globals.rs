//! The global paths that a source defines, and the sources that describe Lua and the hosts.
use super::names::Names;
use crate::parser::{Kind, Next, NodeId, Op, Tree, Visit, parse};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// A statement that gives a global path its value.
#[derive(Clone, Copy, Debug)]
pub struct Definition {
    /// The function statement or the assignment.
    pub statement: NodeId,
    /// What an assignment gives the path.
    pub value: Option<NodeId>,
}

pub type Definitions = BTreeMap<String, Vec<Definition>>;

/// The path of a target, and the name that it starts with. A module without a source has the
/// path `package.loaded.` and its name, from `package.loaded['name'] = value`.
fn path_of(tree: &Tree, target: NodeId) -> Option<(Vec<u8>, NodeId)> {
    let Kind::Index { left, op: Op::Bracket, right, .. } = tree.kind(target) else {
        return tree.dotted(target);
    };
    let (base, root) = tree.dotted(*left)?;
    let name = tree.string_value(*right).filter(|_| base == b"package.loaded")?;
    Some(([&base, &b"."[..], &name].concat(), root))
}

/// The global paths, such as `string.format`, that a source defines when it loads. A function
/// body is left out, because it runs later or never.
pub fn definitions(tree: &Tree, names: &Names) -> Definitions {
    let mut out = Definitions::new();
    let mut add = |target: NodeId, definition: Definition| {
        if let Some((path, root)) = path_of(tree, target)
            && names.binding_of(root).is_none()
        {
            out.entry(String::from_utf8_lossy(&path).into_owned()).or_default().push(definition);
        }
    };
    tree.visit(tree.root, |visit, node, _| {
        match tree.kind(node) {
            Kind::FunctionBody { .. } | Kind::Arrow { .. } => return Next::Skip,
            Kind::FunctionStatement { target, .. } if visit == Visit::Enter => {
                add(*target, Definition { statement: node, value: None });
            }
            Kind::Assign { targets, values, .. } if visit == Visit::Enter => {
                for (i, target) in targets.items.iter().enumerate() {
                    add(*target, Definition { statement: node, value: values.items.get(i).copied() });
                }
            }
            _ => {}
        }
        Next::Go
    });
    out
}

/// A source that describes Lua or a host. Its path is a name such as `<std>` when this program
/// carries it.
pub struct Described {
    pub path: String,
    pub text: Arc<[u8]>,
    /// The global paths that it declares.
    pub globals: Vec<String>,
}

fn root_of(path: &str) -> &str {
    path.split('.').next().unwrap_or(path)
}

impl Described {
    pub fn new(path: String, text: Arc<[u8]>) -> Described {
        let tree = parse(&text);
        let globals = definitions(&tree, &Names::new(&tree)).into_keys().collect();
        Described { path, text, globals }
    }

    /// The text of a module that returns one long string.
    pub fn shipped(name: &str, module: &str) -> Described {
        let start = module.find("[==[\n").expect("the module returns a long string") + "[==[\n".len();
        let end = module.rfind("]==]").expect("the long string ends");
        Described::new(name.to_string(), module.as_bytes()[start..end].into())
    }

    /// Whether it declares the global, or something in it.
    pub fn declares(&self, global: &str) -> bool {
        self.globals.iter().any(|path| root_of(path) == global)
    }
}

/// The names that `@intrinsic` can have, each of which the checker implements.
const INTRINSICS: &[&str] = &["append", "append_all", "assert", "coroutine.create", "coroutine.resume", "coroutine.running", "coroutine.status", "coroutine.wrap", "coroutine.yield", "deep_copy", "deep_merge", "dofile", "getmetatable", "ipairs", "is_empty", "merge", "next", "pairs", "pcall", "require", "select", "setmetatable", "shallow_copy", "sort", "string.byte", "string.find", "string.format", "string.gmatch", "string.match", "type", "unpack", "xpcall"];

/// What describes Lua and the hosts of a project.
pub struct Standard {
    pub sources: Vec<Described>,
    /// Each global path that they declare, such as `string` and `string.format`. It has `vim`,
    /// but not the paths that Neovim itself declares.
    paths: BTreeSet<String>,
}

impl Standard {
    pub fn new(sources: Vec<Described>) -> Standard {
        let mut out = Standard { sources: Vec::new(), paths: BTreeSet::new() };
        sources.into_iter().for_each(|source| out.add(source));
        out
    }

    pub fn add(&mut self, source: Described) {
        self.paths.extend(source.globals.iter().map(|path| root_of(path).to_string()));
        self.paths.extend(source.globals.iter().cloned());
        self.sources.push(source);
    }

    pub fn source(&self, path: &str) -> Option<&Described> {
        self.sources.iter().find(|source| source.path == path)
    }

    pub fn declares(&self, path: &str) -> bool {
        self.paths.contains(path)
    }

    /// Whether a global path is in the library of Lua or of a host.
    pub fn is_library(&self, path: &str) -> bool {
        self.declares(root_of(path))
    }
}

pub fn is_intrinsic(name: &str) -> bool {
    INTRINSICS.contains(&name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::outline;

    fn defined(source: &str) -> Vec<String> {
        let tree = parse(source.as_bytes());
        definitions(&tree, &Names::new(&tree)).into_keys().collect()
    }

    #[test]
    fn a_source_defines_a_global_in_a_block_and_each_target_of_an_assignment() {
        let source = "do\n  function vim.a() end\n  if x then vim.b, vim.c = 1, 2 end\nend";
        assert_eq!(defined(source), ["vim.a", "vim.b", "vim.c"]);
    }

    #[test]
    fn a_source_does_not_define_text_nor_a_field_of_a_local_nor_what_a_function_does_later() {
        assert!(defined("local s = [[\nfunction vim.a() end\nvim.b = 1\n]]").is_empty());
        assert!(defined("local vim = {}\nvim.a = 1\nfunction vim.b() end").is_empty());
        assert!(defined("local function f() vim.a = 1 end").is_empty());
    }

    #[test]
    fn what_a_source_defines_is_among_the_names_that_the_lexer_notes() {
        let source = "function vim.a.b() end vim.c , t[1].d, vim --[[x]] . e = f(vim.g, 1), vim.h == 2";
        let noted: Vec<String> =
            outline(source.as_bytes()).definable.iter().map(|name| String::from_utf8_lossy(name).into()).collect();
        assert_eq!(noted, ["vim.a.b", "vim.c", "vim.e", "vim.g"]);
    }
}
