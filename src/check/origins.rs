//! Which names a value has, and where they are defined.
use super::Checker;
use super::program::only_adds_behavior;
use super::signals::Query;
use super::types::{Entry, Fields, Kind, Origin, Type};
use crate::literal::Key;
use crate::parser::Span;
use crate::types::docs::DocField;
use std::collections::BTreeSet;

pub(super) fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// The first place where `word` stands on its own in `text`.
fn find_word(text: &[u8], word: &[u8]) -> Option<usize> {
    (0..(text.len() + 1).saturating_sub(word.len())).find(|start| {
        let end = start + word.len();
        let is_alone = *start == 0 || !is_word(text[start - 1]);
        is_alone && text[*start..end] == *word && !text.get(end).is_some_and(|next| is_word(*next))
    })
}

/// Adds the texts among `keys`.
fn add_names<'a>(keys: impl IntoIterator<Item = &'a Key>, out: &mut BTreeSet<Vec<u8>>) {
    out.extend(keys.into_iter().filter_map(|key| match key {
        Key::String(name) => Some(name.clone()),
        _ => None,
    }));
}

/// The names of a value's members
impl Checker {
    /// The types that `member` looks into first for a member of `t`.
    fn holders(&self, t: &Type) -> Vec<Type> {
        let t = self.force(t);
        if let Some(writable) = &t.writable {
            return self.holders(writable);
        }
        match &t.kind {
            Kind::Union(members) | Kind::Intersection(members) => {
                members.iter().flat_map(|member| self.holders(member)).collect()
            }
            Kind::String | Kind::Literal(Key::String(_)) => vec![self.namespace("string")],
            Kind::Var { .. } => t.bound().map(|bound| self.holders(&bound)).unwrap_or_default(),
            Kind::Namespace(_) | Kind::Map(..) | Kind::Shape(_) | Kind::Class(..) => vec![t],
            _ => Vec::new(),
        }
    }

    /// The types that `member` looks into when `holder` itself lacks the member.
    fn fallbacks(&self, holder: &Type) -> Vec<Type> {
        match &holder.kind {
            Kind::Class(..) => self.parents(holder),
            Kind::Shape(shape) => shape.meta.borrow().iter().cloned().collect(),
            _ => Vec::new(),
        }
    }

    /// The names that `member` finds in a type, without those that only the type of a key
    /// describes, such as each name in a `table<string, T>`.
    pub(super) fn member_names(&self, t: &Type) -> BTreeSet<Vec<u8>> {
        let mut out = BTreeSet::new();
        self.add_member_names(t, &mut out);
        out
    }

    fn add_member_names(&self, t: &Type, out: &mut BTreeSet<Vec<u8>>) {
        for holder in self.holders(t) {
            match &holder.kind {
                Kind::Namespace(path) => self.add_global_names(path, out),
                Kind::Map(keys, _) => self.add_literals(keys, out),
                Kind::Shape(shape) => {
                    add_names(shape.fields.borrow().keys(), out);
                    add_names(self.added_fields(&holder).keys(), out);
                    self.add_entries(&shape.index.borrow(), out);
                }
                Kind::Class(decl, _) => {
                    add_names(decl.declared.borrow().keys(), out);
                    add_names(self.class_members(decl).keys(), out);
                    self.add_entries(&self.class_index(decl), out);
                }
                _ => {}
            }
            for fallback in self.fallbacks(&holder) {
                self.add_member_names(&fallback, out);
            }
        }
    }

    /// Adds the names one level below a global path.
    fn add_global_names(&self, path: &str, out: &mut BTreeSet<Vec<u8>>) {
        let children = self.listed(Query::Children, path);
        out.extend(children.iter().map(|child| child.as_bytes()[path.len() + 1..].to_vec()));
        let class = self.declared(path, Vec::new());
        if let Some(class) = class.filter(|class| !self.force(class).is_namespace()) {
            self.add_member_names(&class, out);
        }
    }

    /// Adds the texts that a type of keys names, such as `'a'|'b'`.
    fn add_literals(&self, keys: &Type, out: &mut BTreeSet<Vec<u8>>) {
        out.extend(self.members(keys).iter().filter_map(|key| key.string_literal().map(<[u8]>::to_vec)));
    }

    fn add_entries(&self, entries: &[Entry], out: &mut BTreeSet<Vec<u8>>) {
        entries.iter().for_each(|entry| self.add_literals(&entry.key, out));
    }
}

/// Where names are defined
impl Checker {
    /// What `own` gives for each type that a member of `t` comes from. It gives None for a type
    /// that lacks the member.
    pub(super) fn in_each_holder<T>(&self, t: &Type, own: &dyn Fn(&Type) -> Option<T>) -> Vec<T> {
        let mut out = Vec::new();
        for holder in self.holders(t) {
            match own(&holder) {
                Some(found) => out.push(found),
                None => {
                    out.extend(self.fallbacks(&holder).iter().flat_map(|fallback| self.in_each_holder(fallback, own)))
                }
            }
        }
        out
    }

    /// Where the member `name` of a type is defined.
    pub(super) fn member_origins(&self, t: &Type, name: &[u8]) -> Vec<Origin> {
        self.in_each_holder(t, &|holder| self.own_origins(holder, name)).concat()
    }

    /// Where the member `name` of a type is defined, and where each type defines it that the
    /// member takes the place of, such as the method of a parent.
    pub(super) fn all_member_origins(&self, t: &Type, name: &[u8]) -> Vec<Origin> {
        let mut out = Vec::new();
        for holder in self.holders(t) {
            out.extend(self.own_origins(&holder, name).unwrap_or_default());
            for fallback in self.fallbacks(&holder) {
                out.extend(self.all_member_origins(&fallback, name));
            }
        }
        out
    }

    /// Where a type itself defines a member, or None when it lacks the member.
    pub(super) fn own_origins(&self, holder: &Type, name: &[u8]) -> Option<Vec<Origin>> {
        let key = Key::String(name.to_vec());
        let text = String::from_utf8_lossy(name);
        let field = match &holder.kind {
            Kind::Namespace(path) => return Some(self.global_origins(&format!("{path}.{text}"))),
            Kind::Class(decl, _) if decl.declared.borrow().contains_key(&key) => {
                return Some(self.type_origins(&decl.name, Some(&text)));
            }
            Kind::Class(decl, _) => self.class_member(decl, &key),
            Kind::Shape(shape) => {
                let own = shape.fields.borrow().get(&key).cloned();
                own.or_else(|| self.added_fields(holder).remove(&key))
            }
            _ => None,
        };
        Some(field?.from.into_iter().collect())
    }

    /// The fields that the current file gives a table of another file.
    fn added_fields(&self, shape: &Type) -> Fields {
        let file = self.flow().file.borrow().clone();
        file.and_then(|file| file.learned.added.borrow().get(&shape.id).cloned()).unwrap_or_default()
    }

    /// Where the sources of Lua and Neovim define a global path.
    pub(super) fn global_origins(&self, path: &str) -> Vec<Origin> {
        let name = path.rsplit('.').next().unwrap_or(path);
        let mut out = Vec::new();
        for source in self.listed(Query::Paths, path).iter() {
            let (docs, tree) = (self.docs(source), self.source(source));
            for definition in self.global_writes(source).get(path).into_iter().flatten() {
                let line = tree.tree.span(definition.statement).line;
                if !only_adds_behavior(docs.before(line).map(|block| docs.doc(block))) {
                    out.push(self.word_origin(source, line, name));
                }
            }
        }
        if out.is_empty() { self.type_origins(path, None) } else { out }
    }

    /// Where comments declare a type, or one of its fields. It reads the sources again,
    /// because a declaration that only moves stays the same for everything else.
    pub(super) fn type_origins(&self, name: &str, field: Option<&str>) -> Vec<Origin> {
        if let Some(field) = field {
            return self.each_declared_field(name, field.as_bytes(), |path, field| self.byte_origin(path, field.start));
        }
        let mut out = Vec::new();
        for path in self.listed(Query::Names, name).iter() {
            let found = self.find_declaration(path, name);
            let docs = &found.docs;
            for block in &found.blocks {
                let declares = |id: &usize| docs.declarations_in(*id..id + 1).iter().any(|one| one.name == name);
                let comments = docs.blocks[*block].comments.clone().filter(declares);
                out.extend(comments.map(|id| self.word_origin(path, docs.comments[id].span.line, name)));
            }
        }
        out
    }

    /// What `see` gives for each `@field` line of a class that declares the field.
    fn each_declared_field<T>(&self, class: &str, field: &[u8], see: impl Fn(&str, &DocField) -> T) -> Vec<T> {
        let mut out = Vec::new();
        for path in self.listed(Query::Names, class).iter() {
            let found = self.find_declaration(path, class);
            for block in &found.blocks {
                let classes = found.docs.doc(*block).classes.iter().filter(|declared| declared.name == class);
                let fields = classes.flat_map(|class| &class.fields);
                let same = fields.filter(|declared| declared.name() == Some(field));
                out.extend(same.map(|declared| see(path, declared)));
            }
        }
        out
    }

    /// What the `@field` line of a member says about it.
    pub(super) fn field_text(&self, t: &Type, name: &[u8]) -> String {
        let own = |holder: &Type| {
            let key = Key::String(name.to_vec());
            let class = holder.class().filter(|class| class.declared.borrow().contains_key(&key))?;
            let texts = self.each_declared_field(&class.name, name, |_, field| field.text.clone());
            texts.into_iter().find(|text| !text.is_empty())
        };
        self.in_each_holder(t, &own).into_iter().next().unwrap_or_default()
    }

    pub(super) fn byte_origin(&self, path: &str, at: usize) -> Origin {
        let text = self.text(path);
        let before = &text[..at];
        let line_start = before.iter().rposition(|byte| *byte == b'\n').map_or(0, |end| end + 1);
        let line = before.iter().filter(|byte| **byte == b'\n').count() as u32 + 1;
        Origin { path: path.to_string(), line, column: (at - line_start) as u32 + 1 }
    }

    /// The place of a word in a line of a source, or of the line when it lacks the word.
    fn word_origin(&self, path: &str, line: u32, word: &str) -> Origin {
        let text = self.text(path);
        let text = text.split(|byte| *byte == b'\n').nth(line as usize - 1).unwrap_or_default();
        let column = find_word(text, word.as_bytes()).map_or(1, |start| start as u32 + 1);
        Origin { path: path.to_string(), line, column }
    }

    /// Where a value of a type comes from: the body of a function, or a class.
    pub(super) fn value_origins(&self, t: &Type) -> Vec<Origin> {
        let t = self.force(&self.non_nil(t));
        if let Some(body) = t.body() {
            return vec![self.node_origin(&body.file.path, body.file.tree().span(body.node))];
        }
        t.class().map(|class| self.type_origins(&class.name, None)).unwrap_or_default()
    }

    pub(super) fn node_origin(&self, path: &str, span: Span) -> Origin {
        Origin { path: path.to_string(), line: span.line, column: span.column }
    }
}
