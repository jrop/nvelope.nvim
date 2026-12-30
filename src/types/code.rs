//! Writes a types module: the combinators of `lib.lua`, then one entry per class or alias,
//! written as the combinator calls that make its checker, such as
//! `t.optional(t.union(t.literal 'n', t.literal 'v'))`.
use super::annotations::{Alias, Class, Index, scan};
use super::syntax::{self, Field, FieldKey, Literal, Type, TypeKind};
use crate::check::{json_decoder, shake};
use crate::literal::{self, Key, is_list, is_name};
use crate::parser::ast::{Kind, Next, NodeId, Op, Tree, Visit};
use crate::parser::parse;
use crate::transform::requires::Requires;
use crate::{Error, Result, files};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;

/// The combinators, which run in the project that has the types module.
const LIB: &str = include_str!("lib.lua");
/// The functions that the types module gives to the project. This is no source file, because
/// no check can prove the types: a name in a string selects them when the code runs.
const API: &str = r#"local M = {}

--- `value`, when it is of the type `name`, such as `my.Opts` or `string[]?`.
--- Otherwise raise an error that lists each mismatch.
---@generic T
---@param value unknown
---@param name `T`
---@param what? string names the value in the error, in place of `name`
---@return T
function M.check(value, name, what)
  assert(t.check(value, name, what))
  return value
end

--- `value`, when each of its items is of the type `name`. Otherwise raise an
--- error that lists each mismatch.
---@generic T
---@param value unknown
---@param name `T`
---@param what? string names the value in the error, in place of `name[]`
---@return T[]
function M.check_list(value, name, what)
  assert(t.check_list(value, name, what))
  return value
end

--- Refine the LuaCATS class or alias `name` with `predicate`, for what its
--- type cannot say, such as a range. A refined alias checks its type first,
--- then calls `predicate`. A refined class is an object, so `predicate`
--- alone decides, e.g. by its metatable, and must not read its fields.
---@generic T
---@param name `T`
---@param predicate fun(value: T): boolean
---@param expects string how an error names what passes, such as `a number in 0..1`
function M.refine(name, predicate, expects) return t.refine(name, predicate, expects) end

"#;
/// The functions that need a decoder for JSON.
const JSON_API: &str = r#"--- The JSON `text`, with null as nil, when it is of the type `name`. Otherwise
--- raise an error that lists each mismatch, or says why `text` is not JSON.
---@generic T
---@param text string?
---@param name `T`
---@param what? string names the value in the error, in place of `name`
---@return T
function M.check_json(text, name, what) return t.check_json(decode_json, text, name, what) end

--- The JSON `text`, with null as nil, when each of its items is of the type
--- `name`. Otherwise raise as `check_json` does.
---@generic T
---@param text string?
---@param name `T`
---@param what? string names the value in the error, in place of `name[]`
---@return T[]
function M.check_json_list(text, name, what)
  return t.check_json_list(decode_json, text, name, what)
end

"#;

/// The built-in types, each of which has a checker of that name in `lib.lua`.
const BUILTINS: [&str; 12] = [
    "any", "boolean", "function", "integer", "lightuserdata", "nil", "number", "string", "table", "thread",
    "unknown", "userdata",
];

/// Lua code, which can hold any bytes in its strings.
type Code = Vec<u8>;

/// Why a type has no checker. It starts with the `<path>:<line>` at fault.
type Problem = String;

type Checker = std::result::Result<Code, Problem>;

fn call(name: &str, arguments: &[Code]) -> Code {
    [b"t.", name.as_bytes(), b"(", &arguments.join(&b", "[..]), b")"].concat()
}

fn quoted(text: &str) -> Code {
    literal::string(text.as_bytes())
}

/// A table constructor, on one line unless that line is long. A list, such as the items of a
/// tuple, is written without keys.
fn table(fields: &BTreeMap<Key, Code>) -> Code {
    if fields.is_empty() {
        return b"{}".to_vec();
    }
    let is_list = is_list(fields.keys().cloned());
    let part = |(key, value): (&Key, &Code)| match is_list {
        true => value.clone(),
        false => [&literal::key(key)[..], b" = ", value].concat(),
    };
    let parts: Vec<Code> = fields.iter().map(part).collect();
    let line = [b"{ ", &parts.join(&b", "[..])[..], b" }"].concat();
    if line.len() <= 80 {
        return line;
    }
    [b"{\n  ", &parts.join(&b",\n  "[..])[..], b",\n}"].concat()
}

/// What a record accepts besides its fields.
#[derive(Default)]
struct Others {
    exact: bool,
    /// The types of the key and of the value of an index field.
    index: Option<(Code, Code)>,
}

fn record(text: &str, fields: &BTreeMap<Key, Code>, others: Others) -> Code {
    let mut options = BTreeMap::new();
    if others.exact {
        options.insert(Key::String(b"exact".to_vec()), b"true".to_vec());
    }
    if let Some((key, value)) = others.index {
        options.insert(Key::String(b"key".to_vec()), key);
        options.insert(Key::String(b"value".to_vec()), value);
    }
    let mut arguments = vec![quoted(text), table(fields)];
    if !options.is_empty() {
        arguments.push(table(&options));
    }
    call("record", &arguments)
}

fn builtin(name: &str) -> Option<Code> {
    if !BUILTINS.contains(&name) {
        return None;
    }
    let key = literal::key(&Key::String(name.into()));
    Some(if is_name(name.as_bytes()) { [b"t.", &key[..]].concat() } else { [b"t", &key[..]].concat() })
}

fn literal_checker(value: &Literal) -> Code {
    match value {
        Literal::String(text) => [b"t.literal ", &literal::string(text)[..]].concat(),
        Literal::Number(value) => call("literal", &[literal::number(*value).into()]),
        Literal::Boolean(value) => call("literal", &[value.to_string().into()]),
    }
}

fn key_of(key: &Literal) -> Key {
    match key {
        Literal::String(text) => Key::String(text.clone()),
        Literal::Number(value) => Key::Number(*value),
        Literal::Boolean(value) => Key::Boolean(*value),
    }
}

/// The key of a field as a message shows it.
fn label(key: &FieldKey) -> String {
    match key {
        FieldKey::Type(key) => format!("[{}]", key.text),
        FieldKey::Literal(Literal::String(text)) => String::from_utf8_lossy(text).into_owned(),
        FieldKey::Literal(Literal::Number(value)) => literal::number(*value),
        FieldKey::Literal(Literal::Boolean(value)) => value.to_string(),
    }
}

/// Where a type stands, for a message.
struct Context<'a> {
    /// `<path>:<line>` of its comment, or nothing when a check writes it.
    place: Option<&'a str>,
    /// Such as `field 'mode' of my.Opts`.
    what: String,
}

impl Context<'_> {
    fn problem(&self, message: &str) -> Problem {
        let place = self.place.map(|place| format!("{place}: ")).unwrap_or_default();
        format!("{place}{}: {message}", self.what)
    }
}

/// Builds the checkers of an index, each class or alias the first time that something
/// names it.
struct Checkers<'a> {
    index: &'a Index,
    /// The predicate of a refined class checks it alone.
    refined: &'a BTreeSet<String>,
    built: BTreeMap<String, Code>,
    building: HashSet<String>,
}

impl Checkers<'_> {
    /// Builds the checker of the type that a check names, such as `my.Opts` or `string[]?`.
    fn named(&mut self, text: &str) -> std::result::Result<(), Problem> {
        let read = syntax::parse_whole(text.as_bytes())?;
        if let TypeKind::Name { name, args: None } = &read.kind
            && builtin(name).is_none()
        {
            let is_known = self.resolve(name)?;
            return if is_known { Ok(()) } else { Err(format!("unknown class or alias '{text}'")) };
        }
        if self.refined.contains(text) {
            return Err(format!("'{text}' is not the name of a class or an alias, which `refine` takes"));
        }
        let mut has_signature = false;
        read.each(&mut |part| has_signature |= matches!(part.kind, TypeKind::Function(_)));
        if has_signature {
            return Err(format!("cannot check '{text}': only a call shows what a function takes, so write 'function'"));
        }
        let checker = self.checker(&read, &Context { place: None, what: format!("the type '{text}'") })?;
        self.built.insert(text.to_string(), checker);
        Ok(())
    }

    /// Builds the class or alias `name`. False when the index has none of that name.
    fn resolve(&mut self, name: &str) -> std::result::Result<bool, Problem> {
        // A class can name itself, so what is not complete yet counts too.
        if self.built.contains_key(name) || self.building.contains(name) {
            return Ok(true);
        }
        let is_refined = self.refined.contains(name);
        self.building.insert(name.to_string());
        let checker = match (self.index.classes.get(name), self.index.aliases.get(name)) {
            (Some(_), _) if is_refined => Ok(call("refined", &[quoted(name)])),
            (Some(class), _) => self.class(name, class),
            (None, Some(alias)) if is_refined => {
                self.alias(name, alias).map(|inner| call("refined", &[quoted(name), inner]))
            }
            (None, Some(alias)) => self.alias(name, alias),
            (None, None) => {
                self.building.remove(name);
                return Ok(false);
            }
        };
        self.building.remove(name);
        self.built.insert(name.to_string(), checker?);
        Ok(true)
    }

    fn class(&mut self, name: &str, class: &Class) -> Checker {
        let place = &class.place;
        if !class.type_params.is_empty() {
            return Err(format!("{place}: {name} is generic, and generic classes cannot be checked"));
        }
        if let Some(modifier) = class.modifiers.iter().find(|modifier| *modifier != "exact") {
            return Err(format!("{place}: {name} ({modifier}): only the (exact) modifier can be checked"));
        }
        let mut fields = BTreeMap::new();
        let index = self.collect(name, class, &mut fields, &mut HashSet::new())?;
        Ok(record(name, &fields, Others { exact: !class.modifiers.is_empty(), index }))
    }

    /// Adds the fields of `class` and then of its parents to `fields`, where a field of the
    /// class hides the one of a parent. Returns the types of its index field.
    fn collect(
        &mut self,
        name: &str,
        class: &Class,
        fields: &mut BTreeMap<Key, Code>,
        seen: &mut HashSet<String>,
    ) -> std::result::Result<Option<(Code, Code)>, Problem> {
        seen.insert(name.to_string());
        let mut index_field = None;
        for declared in &class.fields {
            let Field { key, optional, value } = &declared.field;
            let what = format!("field '{}' of {name}", label(key));
            let context = Context { place: Some(&declared.place), what };
            let checker = self.checker(value, &context)?;
            match key {
                FieldKey::Type(key) => index_field = Some((self.checker(key, &context)?, checker)),
                FieldKey::Literal(key) => {
                    let checker = if *optional { call("optional", &[checker]) } else { checker };
                    fields.entry(key_of(key)).or_insert(checker);
                }
            }
        }
        let index = self.index;
        for parent in &class.parents {
            match index.classes.get(&parent.text) {
                Some(parent_class) if !seen.contains(&parent.text) => {
                    let inherited = self.collect(&parent.text, parent_class, fields, seen)?;
                    index_field = index_field.or(inherited);
                }
                None if builtin(&parent.text).is_none() => {
                    return Err(format!("{}: parent '{}' of {name}: unknown class", class.place, parent.text));
                }
                _ => {}
            }
        }
        Ok(index_field)
    }

    fn alias(&mut self, name: &str, alias: &Alias) -> Checker {
        let place = &alias.place;
        if !alias.type_params.is_empty() {
            return Err(format!("{place}: {name} is generic, and generic aliases cannot be checked"));
        }
        let context = Context { place: Some(place), what: format!("alias {name}") };
        match &alias.types[..] {
            [] => Err(context.problem("it has no type")),
            [only] => self.checker(only, &context),
            types => Ok(call("union", &self.checkers(types, &context)?)),
        }
    }

    fn checkers(&mut self, types: &[Type], context: &Context) -> std::result::Result<Vec<Code>, Problem> {
        types.iter().map(|item| self.checker(item, context)).collect()
    }

    fn checker(&mut self, read: &Type, context: &Context) -> Checker {
        let unsupported = |kind: &str| {
            Err(context.problem(&format!("cannot check '{}': {kind} types are not supported", read.text)))
        };
        match &read.kind {
            TypeKind::Invalid(message) => Err(context.problem(message)),
            TypeKind::Literal(value) => Ok(literal_checker(value)),
            TypeKind::Array(item) => Ok(call("array", &[self.checker(item, context)?])),
            TypeKind::Optional(inner) => Ok(call("optional", &[self.checker(inner, context)?])),
            TypeKind::Union(members) => Ok(call("union", &self.checkers(members, context)?)),
            TypeKind::Tuple(items) => {
                let items = self.checkers(items, context)?;
                let fields = (1..).map(|i| Key::Number(f64::from(i))).zip(items).collect();
                Ok(record(&read.text, &fields, Others { exact: true, index: None }))
            }
            TypeKind::Table(items) => {
                let (mut fields, mut index) = (BTreeMap::new(), None);
                for Field { key, optional, value } in items {
                    let checker = self.checker(value, context)?;
                    match key {
                        FieldKey::Type(key) => index = Some((self.checker(key, context)?, checker)),
                        FieldKey::Literal(key) => {
                            let checker = if *optional { call("optional", &[checker]) } else { checker };
                            fields.insert(key_of(key), checker);
                        }
                    }
                }
                Ok(record(&read.text, &fields, Others { exact: false, index }))
            }
            // Only a call of a function shows what it takes and returns.
            TypeKind::Function(_) => Ok(b"t[\"function\"]".to_vec()),
            TypeKind::Name { name, args: Some(args) } => match (&**name, &args[..]) {
                ("Readonly", [inner]) => self.checker(inner, context),
                ("table", [key, value]) => {
                    let index = Some((self.checker(key, context)?, self.checker(value, context)?));
                    Ok(record(&read.text, &BTreeMap::new(), Others { exact: false, index }))
                }
                _ => unsupported("generic"),
            },
            TypeKind::Name { name, args: None } => match builtin(name) {
                Some(code) => Ok(code),
                // The type that this names is built first, so its problem shows where
                // something names it.
                None if self.resolve(name)? => Ok([b"t.ref ", &quoted(name)[..]].concat()),
                None => Err(context.problem(&format!("unknown type '{name}'"))),
            },
            TypeKind::Template(_) => unsupported("template"),
            TypeKind::Variadic(_) => unsupported("variadic"),
            TypeKind::Keyof(_) => unsupported("keyof"),
            TypeKind::Intersection(_) => unsupported("intersection"),
            TypeKind::Index { .. } => unsupported("index"),
            TypeKind::Mapped { .. } => unsupported("mapped"),
        }
    }
}

/// What a project does with its types module.
#[derive(Default)]
pub struct Uses {
    /// Each type that a check names, with the `<path>:<line>` of its first check.
    pub names: BTreeMap<String, String>,
    /// The classes that `refine` names.
    pub refined: BTreeSet<String>,
    /// The functions, such as `check`, that the project reads, or nothing when it can read
    /// any of them.
    pub functions: Option<BTreeSet<String>>,
}

/// A types module with the checkers of the classes that `uses` names and of those they
/// reach, and why each name that is not in it cannot be checked. It holds only the
/// combinators and the functions that it needs. The ones for JSON use `json_decoder`, a Lua
/// function, and are left out without one.
pub fn source(
    index: &Index,
    uses: &Uses,
    json_decoder: Option<&str>,
) -> Result<(Vec<u8>, BTreeMap<String, Problem>)> {
    let mut checkers =
        Checkers { index, refined: &uses.refined, built: BTreeMap::new(), building: HashSet::new() };
    let mut problems = BTreeMap::new();
    for name in uses.names.keys() {
        if let Err(problem) = checkers.named(name) {
            problems.insert(name.clone(), problem);
        }
    }
    const LOAD: &str = "local t = require 'types.lib'\n";
    let mut checks = format!("{LOAD}\nlocal entries = t.entries\n").into_bytes();
    for (name, checker) in &checkers.built {
        checks.extend([b"entries[", &quoted(name)[..], b"] = ", checker, b"\n"].concat());
    }
    checks.extend(b"\n");
    checks.extend(API.as_bytes());
    if let Some(decoder) = json_decoder {
        checks.extend(format!("local decode_json = {decoder}\n\n{JSON_API}").as_bytes());
    }
    checks.extend(b"return M\n");
    let read = match &uses.functions {
        Some(functions) => functions.iter().map(|name| format!("types.{name}")).collect::<Vec<_>>().join(", "),
        None => "types".to_string(),
    };
    // This stands for the project, whose own code is too much to follow in each build.
    let project = format!("local types = require 'types.checks'\nreturn {{ {read} }}");
    // Its first comment is for the `nvl check` of this repository.
    let (_, lib) = LIB.split_once("\n\n").expect("the library starts with a comment of its own");
    let (checks_path, lib_path) = ("lua/types/checks.lua", "lua/types/lib.lua");
    let shaken = shake(
        &BTreeMap::from([
            ("lua/types/init.lua".to_string(), project.into_bytes()),
            (checks_path.to_string(), checks),
            (lib_path.to_string(), lib.into()),
        ]),
        &[],
    )?;
    let source = [
        b"---@diagnostic disable\nlocal t = (function()\n",
        &shaken[lib_path][..],
        b"end)()\n",
        &shaken[checks_path][LOAD.len()..],
    ];
    Ok((source.concat(), problems))
}

/// The functions of a types module that take the name of a type, each with the index of that
/// argument.
fn name_argument(function: &str) -> Option<usize> {
    match function {
        "check" | "check_list" | "check_json" | "check_json_list" => Some(1),
        "refine" => Some(0),
        _ => None,
    }
}

/// How the sources of a project, by path below `lua/`, use the types module `module`, and a
/// line for each check whose class the build cannot tell, or which needs to decode JSON when
/// `has_decoder` is false.
fn uses_of(sources: &BTreeMap<String, Vec<u8>>, module: &str, has_decoder: bool) -> (Uses, Vec<Problem>) {
    let mut uses = Uses { functions: Some(BTreeSet::new()), ..Uses::default() };
    let mut problems = Vec::new();
    for (path, source) in sources {
        let tree = parse(source);
        let requires = Requires::new(&tree);
        let mut file = FileUses { path, tree: &tree, requires, module, has_decoder, followed: HashSet::new() };
        tree.visit(tree.root, |visit, node, _| {
            if visit == Visit::Enter {
                file.visit(node, &mut uses, &mut problems);
            }
            Next::Go
        });
    }
    (uses, problems)
}

struct FileUses<'a> {
    path: &'a str,
    tree: &'a Tree,
    requires: Requires<'a>,
    module: &'a str,
    has_decoder: bool,
    /// The uses of the module that this walk understands.
    followed: HashSet<NodeId>,
}

impl FileUses<'_> {
    fn is_module(&self, node: NodeId) -> bool {
        self.requires.module_of(node) == Some(self.module)
    }

    /// The types function that `node` always holds, such as `check`.
    fn types_function(&self, node: NodeId) -> Option<String> {
        let Kind::Index { left, op: Op::Dot, right, .. } = self.tree.kind(self.requires.value(node)?) else {
            return None;
        };
        let name = self.tree.name_of(*right).filter(|_| self.is_module(*left))?;
        Some(String::from_utf8_lossy(name).into_owned())
    }

    fn place(&self, node: NodeId) -> String {
        format!("lua/{}:{}", self.path, self.tree.span(node).line)
    }

    /// Reports a read of a types function, unless the walk understands it.
    fn expect_followed(&self, node: NodeId, function: &str, problems: &mut Vec<Problem>) {
        if self.followed.contains(&node) || name_argument(function).is_none() {
            return;
        }
        problems.push(format!(
            "{}: call `{function}` here with a type, because the build cannot follow it elsewhere",
            self.place(node)
        ));
    }

    fn visit(&mut self, node: NodeId, uses: &mut Uses, problems: &mut Vec<Problem>) {
        match self.tree.kind(node) {
            Kind::Local { names, values, .. } => {
                for (name, value) in names.items.iter().zip(&values.items) {
                    if self.is_module(*name) || self.types_function(*name).is_some() {
                        self.followed.extend([*name, self.tree.strip(*value)]);
                    }
                }
            }
            Kind::Index { left, .. } => {
                let Some(function) = self.types_function(node) else { return };
                self.followed.insert(self.tree.strip(*left));
                self.expect_followed(node, &function, problems);
                if !self.has_decoder && matches!(&*function, "check_json" | "check_json_list") {
                    problems.push(format!(
                        "{}: `{function}` needs a library that decodes JSON: add \"neovim\" to `libs` in \
                         nvelope.json, or decode the text and call `check`",
                        self.place(node)
                    ));
                }
                if let Some(functions) = &mut uses.functions {
                    functions.insert(function);
                }
            }
            Kind::Call { left, arguments, .. } => {
                self.visit_check(node, *left, &arguments.items, uses, problems);
                let load = self.requires.calls.get(&node);
                let loads_module = load.is_some_and(|load| load.module.as_deref() == Some(self.module));
                if loads_module && !self.followed.contains(&node) {
                    uses.functions = None;
                }
            }
            Kind::Name { .. } if !self.followed.contains(&node) => {
                if self.is_module(node) {
                    uses.functions = None;
                }
                if let Some(function) = self.types_function(node) {
                    self.expect_followed(node, &function, problems);
                }
            }
            _ => {}
        }
    }

    /// Reads `types.check(value, 'name')`, or `pcall(types.check, value, 'name')`.
    fn visit_check(
        &mut self,
        node: NodeId,
        callee: NodeId,
        arguments: &[NodeId],
        uses: &mut Uses,
        problems: &mut Vec<Problem>,
    ) {
        let before = match self.requires.holds_global(callee).as_deref() {
            Some(b"pcall") => 1,
            Some(b"xpcall") => 2,
            _ => 0,
        };
        let called = if before > 0 { arguments.first().copied() } else { Some(callee) };
        let Some(called) = called else { return };
        let Some(function) = self.types_function(called) else { return };
        let Some(position) = name_argument(&function) else { return };
        self.followed.insert(self.tree.strip(called));
        let place = self.place(node);
        let name = arguments.get(position + before).and_then(|name| self.tree.string_value(*name));
        let Some(name) = name else {
            problems.push(format!("{place}: the type of a check must be a string literal"));
            return;
        };
        let name = String::from_utf8_lossy(&name).into_owned();
        if function == "refine" {
            uses.refined.insert(name.clone());
        }
        uses.names.entry(name).or_insert(place);
    }
}

/// The types module `module`, such as `myplugin.types`, of the project in the folder `dir`:
/// the checkers of the classes that the checks through `module` name. It fails with the
/// location of each check that it cannot write a checker for. The code runs in a host with
/// the libraries `libs`.
pub fn module(dir: &Path, module: &str, libs: &[String]) -> Result<Vec<u8>> {
    let root = dir.join("lua");
    let mut sources = BTreeMap::new();
    for path in files::lua_files(&root, |_| true)? {
        let source = files::read(&root.join(&path))?.unwrap_or_default();
        sources.insert(path, source);
    }
    let decoder = json_decoder(libs);
    let (uses, mut problems) = uses_of(&sources, module, decoder.is_some());
    let (source, unchecked) = source(&scan(&sources), &uses, decoder)?;
    problems.extend(unchecked.iter().map(|(name, problem)| format!("{}: {problem}", uses.names[name])));
    if problems.is_empty() { Ok(source) } else { Err(Error(problems.join("\n"))) }
}
