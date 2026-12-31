//! Finds every place in the project that names the same variable, global, field, or type. It
//! misses a field in a table type inside a comment, such as `{ x: integer }`, and a table that
//! only later becomes a class.
use super::Checker;
use super::definition::{each_node, field_uses, name_at};
use super::program::File;
use super::types::{Origin, Type};
use crate::parser::{BindingId, Kind, NodeId, Op, Scope, Tree, scope};
use crate::types::docs::DocCast;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

/// Places in sources, by path.
pub type Places = BTreeMap<String, Vec<Range<usize>>>;

/// What the name at the cursor stands for.
pub(super) enum Target {
    /// A variable, by one of its names.
    Variable(NodeId),
    Global,
    /// A class, an alias, or an enum.
    Type,
    /// A field, by where it is defined.
    Field(HashSet<Origin>),
}

/// A use of the field's name in the code of a file.
pub(super) struct Use {
    pub file: Rc<File>,
    pub place: Range<usize>,
    /// What has the field, and its type.
    holder: NodeId,
    pub object: Type,
    origins: HashSet<Origin>,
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

/// What a name stands for
impl Checker {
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

    /// The place of the type name that a comment has at the byte `at`.
    fn type_name_at(&self, path: &str, at: usize) -> Option<Range<usize>> {
        let names = self.docs(path).type_names().into_iter();
        let mut places = names.map(|named| named.start..named.start + named.name.len());
        places.find(|place| place.contains(&at))
    }

    /// Whether a comment of a source declares a type parameter with this name.
    pub(super) fn is_type_parameter(&self, path: &str, name: &str) -> bool {
        self.docs(path).written().1.contains(name)
    }

    /// The name at the byte `at` of a file, and what it stands for.
    pub(super) fn target(&self, path: &str, at: usize) -> Option<(Range<usize>, Target)> {
        let full = self.full_path(path);
        if let Some((place, origin)) = self.field_in_comment(&full, at) {
            return Some((place, Target::Field(HashSet::from([origin]))));
        }
        if let Some(place) = self.type_name_at(&full, at) {
            return Some((place, Target::Type));
        }
        let file = self.read(path);
        let tree = file.tree();
        let node = name_at(tree, at)?;
        let place = tree.span(node).range();
        if let Some(field) = field_uses(tree).get(&node) {
            let object = file.learned.names.borrow().get(&field.object).cloned();
            let origins = object.map(|object| self.origins_seen_from(&file, &object, tree.node_text(node)));
            return Some((place, Target::Field(origins.unwrap_or_default())));
        }
        let scope = scope(tree, None);
        if scope.binding_of.contains_key(&node) {
            return Some((place, Target::Variable(node)));
        }
        scope.globals.contains(&node).then_some((place, Target::Global))
    }

    pub(super) fn origins_seen_from(&self, file: &Rc<File>, object: &Type, name: &[u8]) -> HashSet<Origin> {
        self.seen_from(file, || self.all_member_origins(&self.non_nil(object), name)).into_iter().collect()
    }
}

/// The places that name a target
impl Checker {
    /// The sources of the project that hold `name`, by full path. A check skips hidden files such
    /// as `.nvim.lua`, so those count when the editor has them open.
    pub(super) fn paths_with(&self, name: &str) -> Vec<String> {
        let mut paths: BTreeSet<String> = self.own().paths.iter().cloned().collect();
        paths.extend(self.buffers.borrow().keys().cloned());
        paths.retain(|path| self.text(path).windows(name.len()).any(|part| part == name.as_bytes()));
        paths.into_iter().collect()
    }

    /// The variable's names in the code, and in the tags about it.
    pub(super) fn variable_places(&self, file: &File, node: NodeId) -> Vec<Range<usize>> {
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
    fn uses_of(&self, paths: &[String], name: &[u8]) -> Vec<Use> {
        let mut uses = Vec::new();
        for path in paths {
            let file = self.file(path);
            self.check_file(&file);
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
                uses.push(Use { file: file.clone(), place, holder, object, origins });
            }
        }
        uses
    }

    /// The uses of the field that `origins` define, and all its definitions. A value that can be
    /// one of two classes ties their fields together, so the search goes on until it finds no
    /// other definition.
    pub(super) fn uses_of_field(
        &self,
        paths: &[String],
        name: &str,
        mut origins: HashSet<Origin>,
    ) -> (Vec<Use>, HashSet<Origin>) {
        let mut open = self.uses_of(paths, name.as_bytes());
        let mut same: Vec<Use> = Vec::new();
        loop {
            let (found, rest): (Vec<Use>, Vec<Use>) =
                open.into_iter().partition(|one| !one.origins.is_disjoint(&origins));
            open = rest;
            if found.is_empty() {
                return (same, origins);
            }
            origins.extend(found.iter().flat_map(|one| one.origins.iter().cloned()));
            same.extend(found);
        }
    }

    /// Where the code uses a field, and where comments declare it or cast it.
    pub(super) fn field_places(
        &self,
        paths: &[String],
        name: &str,
        uses: &[Use],
        origins: &HashSet<Origin>,
    ) -> Places {
        let mut places = Places::new();
        for one in uses {
            places.entry(one.file.path.clone()).or_default().push(one.place.clone());
        }
        for file in uses.iter().map(|one| (one.file.id, &one.file)).collect::<BTreeMap<_, _>>().into_values() {
            let holders = uses.iter().filter(|one| Rc::ptr_eq(&one.file, file)).map(|one| one.holder);
            places.entry(file.path.clone()).or_default().extend(cast_places(file, holders, name));
        }
        for path in paths {
            for start in self.declared_fields(path, name.as_bytes()) {
                if origins.contains(&self.byte_origin(path, start)) {
                    places.entry(path.clone()).or_default().push(start..start + name.len());
                }
            }
        }
        places
    }

    pub(super) fn global_places(&self, paths: &[String], name: &str) -> Places {
        let places_in = |path: &String| {
            let source = self.source(path);
            let tree = &source.tree;
            let same = scope(tree, None).globals.into_iter().filter(|node| tree.node_text(*node) == name.as_bytes());
            let mut found: Vec<Range<usize>> = same.map(|node| tree.span(node).range()).collect();
            found.sort_by_key(|place| place.start);
            (path.clone(), found)
        };
        paths.iter().map(places_in).filter(|(_, found)| !found.is_empty()).collect()
    }

    pub(super) fn type_places(&self, paths: &[String], name: &str) -> Places {
        let places_in = |path: &String| {
            let same = self.docs(path).type_names().into_iter().filter(|named| named.name == name);
            (path.clone(), same.map(|named| named.start..named.start + name.len()).collect::<Vec<_>>())
        };
        paths.iter().map(places_in).filter(|(_, found)| !found.is_empty()).collect()
    }

    /// Every place, by path below the root, that names what the byte `at` of a file names. The
    /// place that go to definition finds counts only `with_definition`.
    pub fn references(&self, path: &str, at: usize, with_definition: bool) -> Places {
        let Some((place, target)) = self.target(path, at) else { return Places::new() };
        let full = self.full_path(path);
        let name = String::from_utf8_lossy(&self.text(&full)[place]).into_owned();
        let paths = self.paths_with(&name);
        let mut places = match target {
            Target::Variable(node) => Places::from([(full, self.variable_places(&self.read(path), node))]),
            Target::Global => self.global_places(&paths, &name),
            // The same name can be another type parameter in the next comment.
            Target::Type if self.is_type_parameter(&full, &name) => Places::new(),
            Target::Type => self.type_places(&paths, &name),
            // No place defines a field of a table type in a comment, so only its own file is sure.
            Target::Field(origins) if origins.is_empty() => {
                let same = self.highlights(path, at);
                Places::from([(full, same.into_iter().map(|one| one.span.range()).collect())])
            }
            Target::Field(origins) => {
                let (uses, origins) = self.uses_of_field(&paths, &name, origins);
                self.field_places(&paths, &name, &uses, &origins)
            }
        };
        if !with_definition {
            let definitions = self.definition(path, at);
            for (path, places) in &mut places {
                places.retain(|place| !definitions.contains(&self.byte_origin(path, place.start)));
            }
        }
        self.places_below_root(places)
    }

    pub(super) fn places_below_root(&self, places: Places) -> Places {
        places.into_iter().map(|(path, places)| (self.below_root(&path).to_string(), places)).collect()
    }
}
