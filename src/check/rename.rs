//! Finds every place that has to change when a variable, a global, a field, or a type gets another
//! name. It fails when the new name is taken, or when a person does not edit a definition. It
//! misses a field in a table type inside a comment, such as `{ x: integer }`, and a table that
//! only later becomes a class. The check then reports the name that stayed.
use super::Checker;
use super::definition::{each_node, field_uses, name_at};
use super::highlight::written_names;
use super::origins::is_word;
use super::program::File;
use super::types::{Origin, Type};
use crate::literal::is_name;
use crate::parser::{BindingId, Kind, NodeId, Op, Scope, Tree, parse, scope};
use crate::types::docs::DocCast;
use crate::{Result, bail, files};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

/// The places to change, by path below the root.
pub type Places = BTreeMap<String, Vec<Range<usize>>>;

/// What the name at the cursor stands for.
enum Target {
    /// A variable, by one of its names.
    Variable(NodeId),
    Global,
    /// A class, an alias, or an enum.
    Type,
    /// A field, by where it is defined.
    Field(HashSet<Origin>),
}

/// A use of the field's name in the code of a file.
struct Use {
    file: Rc<File>,
    line: u32,
    place: Range<usize>,
    /// What has the field, and its type.
    holder: NodeId,
    object: Type,
    origins: HashSet<Origin>,
}

/// Whether a comment can declare a type with this name, such as `my.Box`.
fn is_type_name(text: &str) -> bool {
    let is_part = |part: &str| !part.is_empty() && part.bytes().all(is_word);
    text.split('.').all(is_part) && !text.starts_with(|first: char| first.is_ascii_digit())
}

/// What each name of a source refers to, in source order: a variable by its number, a global,
/// or neither.
fn references(tree: &Tree) -> Vec<(bool, Option<u32>)> {
    let scope = scope(tree, None);
    let globals: HashSet<NodeId> = scope.globals.iter().copied().collect();
    let mut names = Vec::new();
    each_node(tree, |node, _| {
        if matches!(tree.kind(node), Kind::Name { .. }) {
            names.push((globals.contains(&node), scope.binding_of.get(&node).map(|binding| binding.0)));
        }
    });
    names
}

/// Fails when a new name would make some name of a source refer to something else, such as when
/// `size` becomes `width` where another `width` is in scope.
fn check_references(file: &File, path: &str, places: &[Range<usize>], name: &str) -> Result<()> {
    let mut text = file.tree().source.to_vec();
    for place in places.iter().rev() {
        text.splice(place.clone(), name.bytes());
    }
    if references(&parse(&text)) != references(file.tree()) {
        bail!("{path} already uses the name `{name}` in the same scope");
    }
    Ok(())
}

/// Each name of a field in the code, also as a string in `box['size']`, with what has the field.
fn field_names(tree: &Tree) -> Vec<(Range<usize>, NodeId)> {
    let uses = field_uses(tree).into_iter();
    let mut out: Vec<_> = uses.map(|(name, field)| (tree.span(name).range(), field.object)).collect();
    each_node(tree, |node, parent| {
        let (key, holder) = match tree.kind(node) {
            Kind::Index { left, op: Op::Bracket | Op::NavBracket, right, .. } => (*right, *left),
            Kind::IndexedField { key, .. } => (*key, parent.expect("a table has the field")),
            _ => return,
        };
        if matches!(tree.kind(key), Kind::String { .. }) {
            let Range { start, end } = tree.span(key).range();
            out.push((start + 1..end - 1, holder));
        }
    });
    out
}

/// The variables that a `@cast` at the byte `at` can be about.
fn seen_by_cast<'a>(tree: &'a Tree, names: &Scope, at: usize) -> HashMap<&'a [u8], BindingId> {
    let mut refers: HashSet<NodeId> = names.globals.iter().copied().collect();
    refers.extend(names.bindings.iter().flat_map(|binding| binding.reads.iter().chain(&binding.writes)));
    // A cast is about the variables that the code below it can see. A declaration does not see
    // any, so this takes the first name that refers to something.
    let mut below = None;
    each_node(tree, |node, _| {
        if below.is_none() && tree.span(node).start as usize > at && refers.contains(&node) {
            below = Some(node);
        }
    });
    below.and_then(|below| scope(tree, Some(below)).visible).unwrap_or_default()
}

fn casts_of(file: &File) -> impl Iterator<Item = &DocCast> {
    (0..file.docs.blocks.len()).flat_map(|block| &file.docs.doc(block).casts)
}

/// Where a `@cast`, such as one of `box.size`, names the field `name` of one of `holders`.
fn cast_places(file: &File, holders: impl Iterator<Item = NodeId>, name: &str) -> Vec<Range<usize>> {
    let tree = file.tree();
    let names = scope(tree, None);
    let paths = holders.filter_map(|holder| tree.dotted(holder));
    let held: HashSet<_> = paths.map(|(path, root)| (path, names.binding_of.get(&root).copied())).collect();
    let mut out = Vec::new();
    for DocCast { name: cast, .. } in casts_of(file) {
        for (dot, _) in cast.name.match_indices('.') {
            let field = cast.name[dot + 1..].split('.').next();
            let root = cast.name.split('.').next().unwrap_or_default().as_bytes();
            let is_held = || {
                let binding = seen_by_cast(tree, &names, cast.start).get(root).copied();
                held.contains(&(cast.name.as_bytes()[..dot].to_vec(), binding))
            };
            if field == Some(name) && is_held() {
                let start = cast.start + dot + 1;
                out.push(start..start + name.len());
            }
        }
    }
    out
}

impl Checker {
    /// Why a person does not edit a source: nothing keeps a change to it.
    fn why_fixed(&self, path: &str) -> Option<&'static str> {
        let below = self.below_root(path);
        if below == path {
            return Some("it is not in the project");
        }
        let mut folders = below.match_indices('/').map(|(end, _)| &below[..end]);
        if folders.clone().any(files::is_vendor) {
            return Some("`nvl install` writes that file");
        }
        if folders.any(files::is_filled_by_tool) {
            return Some("another tool writes that file");
        }
        let script = path.strip_suffix(".lua").map(|module| format!("{module}.build.lua"));
        script.filter(|script| self.own().paths.contains(script)).map(|_| "`nvl build` writes that file")
    }

    /// Whether a person writes the file at a path below the root.
    pub fn is_hand_written(&self, path: &str) -> bool {
        self.why_fixed(&self.full_path(path)).is_none()
    }

    /// The sources that a person edits, by full path. A check skips hidden files such as
    /// `.nvim.lua`, so those count when the editor has them open.
    fn edited(&self) -> BTreeSet<String> {
        let open: Vec<String> = self.buffers.borrow().keys().cloned().collect();
        let own = self.own();
        let all = own.paths.iter().cloned().chain(open);
        all.filter(|path| self.why_fixed(path).is_none()).collect()
    }

    /// The sources that a person edits and that hold `name`, checked.
    fn files_with(&self, name: &[u8]) -> Result<Vec<Rc<File>>> {
        let mut files = Vec::new();
        for path in self.edited() {
            if !self.text(&path).windows(name.len()).any(|part| part == name) {
                continue;
            }
            let file = self.file(&path);
            if !file.tree().errors.is_empty() {
                bail!("{} has syntax errors", self.below_root(&path));
            }
            self.check_file(&file);
            files.push(file);
        }
        Ok(files)
    }

    /// Fails unless a person can edit every definition of `name`.
    fn check_origins<'a>(&self, name: &str, origins: impl IntoIterator<Item = &'a Origin>) -> Result<()> {
        let mut origins = origins.into_iter().peekable();
        if origins.peek().is_none() {
            bail!("cannot rename `{name}`: nothing tells where it is defined");
        }
        for origin in origins {
            if let Some(why) = self.why_fixed(&origin.path) {
                bail!("cannot rename `{name}`: {} defines it, and {why}", self.below_root(&origin.path));
            }
        }
        Ok(())
    }

    /// The fields called `name` that the comments of a source declare: where each name starts.
    fn declared_fields(&self, path: &str, name: &[u8]) -> Vec<usize> {
        let docs = self.docs(path);
        let classes = (0..docs.blocks.len()).flat_map(|block| &docs.doc(block).classes);
        let fields = classes.flat_map(|class| &class.fields);
        fields.filter(|declared| declared.name() == Some(name)).map(|declared| declared.start).collect()
    }

    /// The field that a comment declares at the byte `at`.
    fn field_in_comment(&self, path: &str, at: usize) -> Option<(Range<usize>, Origin)> {
        let docs = self.docs(path);
        let classes = (0..docs.blocks.len()).flat_map(|block| &docs.doc(block).classes);
        classes.flat_map(|class| &class.fields).find_map(|declared| {
            let place = declared.start..declared.start + declared.name()?.len();
            place.contains(&at).then(|| (place, self.byte_origin(path, declared.start)))
        })
    }

    /// The type that a comment names at the byte `at`.
    fn type_name_at(&self, path: &str, at: usize) -> Option<(Range<usize>, String)> {
        let names = self.docs(path).type_names().into_iter();
        let mut places = names.map(|named| (named.start..named.start + named.name.len(), named.name));
        places.find(|(place, _)| place.contains(&at))
    }

    /// The name at the byte `at`, and what it stands for.
    fn target(&self, path: &str, at: usize) -> Result<(Range<usize>, Target)> {
        let full = self.full_path(path);
        if let Some(why) = self.why_fixed(&full) {
            bail!("cannot rename in {path}: {why}");
        }
        if let Some((place, origin)) = self.field_in_comment(&full, at) {
            return Ok((place, Target::Field(HashSet::from([origin]))));
        }
        if let Some((place, name)) = self.type_name_at(&full, at) {
            if self.docs(&full).written().1.contains(&*name) {
                bail!("cannot rename the type parameter `{name}`");
            }
            self.check_origins(&name, &self.type_origins(&name, None))?;
            return Ok((place, Target::Type));
        }
        let file = self.read(path);
        let tree = file.tree();
        if !tree.errors.is_empty() {
            bail!("{path} has syntax errors");
        }
        let Some(node) = name_at(tree, at) else { bail!("there is no variable or field here") };
        let (place, name) = (tree.span(node).range(), file.text(node));
        if let Some(field) = field_uses(tree).get(&node) {
            let object = file.learned.names.borrow().get(&field.object).cloned();
            let origins = object.map(|object| self.origins_seen_from(&file, &object, name.as_bytes()));
            let origins = origins.unwrap_or_default();
            self.check_origins(&name, &origins)?;
            return Ok((place, Target::Field(origins)));
        }
        let scope = scope(tree, None);
        if let Some(binding) = scope.binding_of.get(&node) {
            if scope.bindings[binding.0 as usize].declaration.is_none() {
                bail!("`{name}` is the name that Lua gives to the first argument of a method");
            }
            return Ok((place, Target::Variable(node)));
        }
        if scope.globals.contains(&node) {
            let origins = self.global_origins(&name);
            // The project's own assignment to a global needs no annotation.
            if !origins.is_empty() || !self.assigns_global(name.as_bytes())? {
                self.check_origins(&name, &origins)?;
            }
            return Ok((place, Target::Global));
        }
        bail!("there is no variable or field here")
    }

    fn assigns_global(&self, name: &[u8]) -> Result<bool> {
        Ok(self.files_with(name)?.iter().any(|file| {
            let tree = file.tree();
            let written = written_names(tree);
            scope(tree, None).globals.iter().any(|node| tree.node_text(*node) == name && written.contains(node))
        }))
    }

    fn origins_seen_from(&self, file: &Rc<File>, object: &Type, name: &[u8]) -> HashSet<Origin> {
        self.seen_from(file, || self.all_member_origins(&self.non_nil(object), name)).into_iter().collect()
    }

    /// The variable's names in the code, and in the tags about it.
    fn variable_places(&self, file: &File, node: NodeId) -> Vec<Range<usize>> {
        let tree = file.tree();
        let names = scope(tree, None);
        let binding = names.binding_of[&node];
        let mut places: BTreeSet<(usize, usize)> = BTreeSet::new();
        let mut add = |place: Range<usize>| places.insert((place.start, place.end));
        for (node, _) in names.binding_of.iter().filter(|(_, of)| **of == binding) {
            add(tree.span(*node).range());
        }
        let bound = &names.bindings[binding.0 as usize];
        let name = bound.name;
        // `x` and `x.field` in a tag both name the variable `x`.
        let is_named = |text: &str| text.split('.').next().is_some_and(|first| first.as_bytes() == name);

        each_node(tree, |node, _| {
            let (Kind::FunctionBody { params, .. } | Kind::Arrow { params, .. }) = tree.kind(node) else { return };
            if !bound.declaration.is_some_and(|declaration| params.names.items.contains(&declaration)) {
                return;
            }
            let Some(block) = file.docs.before(tree.span(node).line) else { return };
            for param in file.docs.doc(block).param_names.iter().filter(|param| is_named(&param.name)) {
                add(param.start..param.start + name.len());
            }
            for comment in &file.docs.comments[file.docs.blocks[block].comments.clone()] {
                let end = (comment.pos + name.len()).min(tree.source.len());
                let is_alone = tree.source.get(end).is_none_or(|next| next.is_ascii_whitespace());
                if comment.tag(&tree.source) == "return_cast" && tree.source[comment.pos..end] == *name && is_alone {
                    add(comment.pos..end);
                }
            }
        });

        for cast in casts_of(file).filter(|cast| is_named(&cast.name.name)) {
            if seen_by_cast(tree, &names, cast.name.start).get(name) == Some(&binding) {
                add(cast.name.start..cast.name.start + name.len());
            }
        }
        places.into_iter().map(|(start, end)| start..end).collect()
    }

    /// Every use of a field called `name`, whichever table has it.
    fn uses_of(&self, name: &[u8]) -> Result<Vec<Use>> {
        let mut uses = Vec::new();
        for file in self.files_with(name)? {
            let tree = file.tree();
            let mut known: HashMap<u32, HashSet<Origin>> = HashMap::new();
            for (place, holder) in field_names(tree) {
                if tree.source[place.clone()] != *name {
                    continue;
                }
                let Some(object) = file.learned.names.borrow().get(&holder).cloned() else {
                    continue;
                };
                let find = || self.origins_seen_from(&file, &object, name);
                let origins = known.entry(object.id).or_insert_with(find).clone();
                let line = file.position(place.start).line;
                uses.push(Use { file: file.clone(), line, place, holder, object, origins });
            }
        }
        Ok(uses)
    }

    /// The uses of the field that `wanted` defines, and its declarations in comments. A value
    /// that can be one of two classes ties their fields together, so the search goes on until
    /// it finds no other definition.
    fn field_places(&self, name: &str, mut wanted: HashSet<Origin>, new_name: &str) -> Result<Places> {
        let mut open = self.uses_of(name.as_bytes())?;
        let mut same: Vec<Use> = Vec::new();
        loop {
            let (found, rest): (Vec<Use>, Vec<Use>) =
                open.into_iter().partition(|one| !one.origins.is_disjoint(&wanted));
            open = rest;
            if found.is_empty() {
                break;
            }
            wanted.extend(found.iter().flat_map(|one| one.origins.iter().cloned()));
            same.extend(found);
        }
        self.check_origins(name, &wanted)?;

        let mut places = Places::new();
        for one in &same {
            if !self.origins_seen_from(&one.file, &one.object, new_name.as_bytes()).is_empty() {
                let path = self.below_root(&one.file.path);
                bail!("{path}:{}: the value already has a field `{new_name}`", one.line);
            }
            places.entry(one.file.path.clone()).or_default().push(one.place.clone());
        }
        for file in same.iter().map(|one| (one.file.id, &one.file)).collect::<BTreeMap<_, _>>().into_values() {
            let holders = same.iter().filter(|one| Rc::ptr_eq(&one.file, file)).map(|one| one.holder);
            places.entry(file.path.clone()).or_default().extend(cast_places(file, holders, name));
        }
        for path in self.edited() {
            for start in self.declared_fields(&path, name.as_bytes()) {
                if wanted.contains(&self.byte_origin(&path, start)) {
                    places.entry(path.clone()).or_default().push(start..start + name.len());
                }
            }
        }
        // A definition that is none of these places would keep the old name.
        for origin in &wanted {
            let found = places.get(&origin.path).into_iter().flatten();
            if !found.into_iter().any(|place| self.byte_origin(&origin.path, place.start).line == origin.line) {
                let path = self.below_root(&origin.path);
                bail!("nvl cannot rename the `{name}` that {path}:{} defines", origin.line);
            }
        }
        Ok(places)
    }

    fn global_places(&self, name: &str, new_name: &str) -> Result<Places> {
        if !self.global_origins(new_name).is_empty() || self.assigns_global(new_name.as_bytes())? {
            bail!("there already is a global `{new_name}`");
        }
        let mut places = Places::new();
        for file in self.files_with(name.as_bytes())? {
            let tree = file.tree();
            let same = scope(tree, None).globals.into_iter().filter(|node| tree.node_text(*node) == name.as_bytes());
            let mut found: Vec<Range<usize>> = same.map(|node| tree.span(node).range()).collect();
            found.sort_by_key(|place| place.start);
            if !found.is_empty() {
                check_references(&file, self.below_root(&file.path), &found, new_name)?;
                places.insert(file.path.clone(), found);
            }
        }
        Ok(places)
    }

    fn type_places(&self, name: &str, new_name: &str) -> Result<Places> {
        if self.is_type(new_name) {
            bail!("there already is a type `{new_name}`");
        }
        let mut places = Places::new();
        for path in self.edited() {
            let docs = self.docs(&path);
            let same = docs.type_names().into_iter().filter(|named| named.name == name);
            let found: Vec<Range<usize>> = same.map(|named| named.start..named.start + name.len()).collect();
            if found.is_empty() {
                continue;
            }
            if docs.written().1.contains(new_name) {
                bail!("`{new_name}` is a type parameter in {}", self.below_root(&path));
            }
            places.insert(path, found);
        }
        Ok(places)
    }

    /// The name at the byte `at` of a file, when it can get another one.
    pub fn renamed_name(&self, path: &str, at: usize) -> Result<Range<usize>> {
        Ok(self.target(path, at)?.0)
    }

    /// The places that hold the name at the byte `at` of a file, and have to change with it.
    pub fn rename(&self, path: &str, at: usize, new_name: &str) -> Result<Places> {
        let (place, target) = self.target(path, at)?;
        if matches!(target, Target::Type) && !is_type_name(new_name) {
            bail!("`{new_name}` is not the name of a type");
        }
        if !matches!(target, Target::Type) && !is_name(new_name.as_bytes()) {
            bail!("`{new_name}` is not a name");
        }
        let full = self.full_path(path);
        let name = String::from_utf8_lossy(&self.text(&full)[place]).into_owned();
        if name == new_name {
            return Ok(Places::new());
        }
        let places = match target {
            Target::Variable(node) => {
                let file = self.read(path);
                let places = self.variable_places(&file, node);
                check_references(&file, path, &places, new_name)?;
                Places::from([(full, places)])
            }
            Target::Type => self.type_places(&name, new_name)?,
            Target::Global => self.global_places(&name, new_name)?,
            Target::Field(origins) => self.field_places(&name, origins, new_name)?,
        };
        Ok(places.into_iter().map(|(path, places)| (self.below_root(&path).to_string(), places)).collect())
    }
}
