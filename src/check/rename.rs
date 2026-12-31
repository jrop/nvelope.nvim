//! Gives a variable, a global, a field, or a type another name, in every place that
//! `references.rs` finds. It fails when the new name is taken, or when a person does not edit a
//! definition. The check then reports the name that stayed in a place that the search misses.
use super::Checker;
use super::definition::each_node;
use super::highlight::written_names;
use super::origins::is_word;
use super::references::{Places, Target};
use super::types::Origin;
use crate::literal::is_name;
use crate::parser::{Kind, NodeId, Tree, parse, scope};
use crate::{Result, bail, files};
use std::collections::HashSet;
use std::ops::Range;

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
fn check_references(tree: &Tree, path: &str, places: &[Range<usize>], name: &str) -> Result<()> {
    let mut text = tree.source.to_vec();
    for place in places.iter().rev() {
        text.splice(place.clone(), name.bytes());
    }
    if references(&parse(&text)) != references(tree) {
        bail!("{path} already uses the name `{name}` in the same scope");
    }
    Ok(())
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
        script.filter(|script| self.own().has(script)).map(|_| "`nvl build` writes that file")
    }

    /// Whether a person writes the file at a path below the root.
    pub fn is_hand_written(&self, path: &str) -> bool {
        self.why_fixed(&self.full_path(path)).is_none()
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

    /// The sources that a person edits and that hold `name`, by full path.
    fn edited_with(&self, name: &str) -> Vec<String> {
        let paths = self.paths_with(name).into_iter();
        paths.filter(|path| self.why_fixed(path).is_none()).collect()
    }

    /// Fails when one of the sources does not parse, because a guess is no reason to edit it.
    fn check_syntax<'a>(&self, paths: impl IntoIterator<Item = &'a String>) -> Result<()> {
        match paths.into_iter().find(|path| !self.source(path).tree.errors.is_empty()) {
            Some(path) => bail!("{} has syntax errors", self.below_root(path)),
            None => Ok(()),
        }
    }

    fn assigns_global(&self, name: &str) -> Result<bool> {
        let paths = self.edited_with(name);
        self.check_syntax(&paths)?;
        Ok(paths.iter().any(|path| {
            let tree = &self.source(path).tree;
            let written = written_names(tree);
            let is_written = |node: &NodeId| tree.node_text(*node) == name.as_bytes() && written.contains(node);
            scope(tree, None).globals.iter().any(is_written)
        }))
    }

    /// The name at the byte `at` of a file, and what it stands for. It fails when nothing can get
    /// another name there.
    fn renamed(&self, path: &str, at: usize) -> Result<(String, Range<usize>, Target)> {
        let full = self.full_path(path);
        if let Some(why) = self.why_fixed(&full) {
            bail!("cannot rename in {path}: {why}");
        }
        let found = self.target(path, at);
        if !matches!(found, Some((_, Target::Type))) {
            self.check_syntax([&full])?;
        }
        let Some((place, target)) = found else { bail!("there is no variable or field here") };
        let name = String::from_utf8_lossy(&self.text(&full)[place.clone()]).into_owned();
        match &target {
            Target::Variable(node) => {
                let source = self.source(&full);
                let scope = scope(&source.tree, None);
                if scope.bindings[scope.binding_of[node].0 as usize].declaration.is_none() {
                    bail!("`{name}` is the name that Lua gives to the first argument of a method");
                }
            }
            Target::Global => {
                let origins = self.global_origins(&name);
                // The project's own assignment to a global needs no annotation.
                if !origins.is_empty() || !self.assigns_global(&name)? {
                    self.check_origins(&name, &origins)?;
                }
            }
            Target::Type if self.is_type_parameter(&full, &name) => {
                bail!("cannot rename the type parameter `{name}`")
            }
            Target::Type => self.check_origins(&name, &self.type_origins(&name, None))?,
            Target::Field(origins) => self.check_origins(&name, origins)?,
        }
        Ok((name, place, target))
    }

    fn rename_field(&self, name: &str, origins: HashSet<Origin>, new_name: &str) -> Result<Places> {
        let paths = self.edited_with(name);
        self.check_syntax(&paths)?;
        let (uses, origins) = self.uses_of_field(&paths, name, origins);
        self.check_origins(name, &origins)?;
        for one in &uses {
            if !self.origins_seen_from(&one.file, &one.object, new_name.as_bytes()).is_empty() {
                let path = self.below_root(&one.file.path);
                let line = one.file.position(one.place.start).line;
                bail!("{path}:{line}: the value already has a field `{new_name}`");
            }
        }
        let places = self.field_places(&paths, name, &uses, &origins);
        // A definition that is none of these places would keep the old name.
        for origin in &origins {
            let found = places.get(&origin.path).into_iter().flatten();
            if !found.into_iter().any(|place| self.byte_origin(&origin.path, place.start).line == origin.line) {
                let path = self.below_root(&origin.path);
                bail!("nvl cannot rename the `{name}` that {path}:{} defines", origin.line);
            }
        }
        Ok(places)
    }

    fn rename_global(&self, name: &str, new_name: &str) -> Result<Places> {
        if !self.global_origins(new_name).is_empty() || self.assigns_global(new_name)? {
            bail!("there already is a global `{new_name}`");
        }
        let paths = self.edited_with(name);
        self.check_syntax(&paths)?;
        let places = self.global_places(&paths, name);
        for (path, found) in &places {
            check_references(&self.source(path).tree, self.below_root(path), found, new_name)?;
        }
        Ok(places)
    }

    fn rename_type(&self, name: &str, new_name: &str) -> Result<Places> {
        if self.is_type(new_name) {
            bail!("there already is a type `{new_name}`");
        }
        let places = self.type_places(&self.edited_with(name), name);
        if let Some(path) = places.keys().find(|path| self.is_type_parameter(path, new_name)) {
            bail!("`{new_name}` is a type parameter in {}", self.below_root(path));
        }
        Ok(places)
    }

    /// The name at the byte `at` of a file, when it can get another one.
    pub fn renamed_name(&self, path: &str, at: usize) -> Result<Range<usize>> {
        Ok(self.renamed(path, at)?.1)
    }

    /// The places that hold the name at the byte `at` of a file, and have to change with it, by
    /// path below the root.
    pub fn rename(&self, path: &str, at: usize, new_name: &str) -> Result<Places> {
        let (name, _, target) = self.renamed(path, at)?;
        if matches!(target, Target::Type) && !is_type_name(new_name) {
            bail!("`{new_name}` is not the name of a type");
        }
        if !matches!(target, Target::Type) && !is_name(new_name.as_bytes()) {
            bail!("`{new_name}` is not a name");
        }
        if name == new_name {
            return Ok(Places::new());
        }
        let places = match target {
            Target::Variable(node) => {
                let file = self.read(path);
                let places = self.variable_places(&file, node);
                check_references(file.tree(), path, &places, new_name)?;
                Places::from([(self.full_path(path), places)])
            }
            Target::Type => self.rename_type(&name, new_name)?,
            Target::Global => self.rename_global(&name, new_name)?,
            Target::Field(origins) => self.rename_field(&name, origins, new_name)?,
        };
        Ok(self.places_below_root(places))
    }
}
