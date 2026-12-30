//! What the comment above a field says about its use: who may use it, and whether anyone still
//! should.
use super::Checker;
use super::signals::Query;
use super::types::{Kind, Type};
use crate::literal::Key;
use crate::types::docs::Access;

/// What a comment says about a field of one type.
#[derive(Default)]
struct Marks {
    access: Option<Access>,
    deprecated: Option<String>,
    /// The files that may use the field whatever `access` says.
    files: Vec<String>,
}

impl Checker {
    /// The marks of a field that a type itself has, or None when it lacks the field.
    fn own_marks(&self, holder: &Type, name: &[u8]) -> Option<Marks> {
        let class = holder.class();
        let mut files = class.map(|class| self.listed(Query::Names, &class.name).to_vec()).unwrap_or_default();
        let declared = class.and_then(|class| class.declared.borrow().get(&Key::String(name.to_vec())).cloned());
        if let Some(declared) = declared {
            return Some(Marks { access: declared.access, deprecated: None, files });
        }
        if let Kind::Namespace(path) = &holder.kind {
            return Some(self.global_marks(&format!("{path}.{}", String::from_utf8_lossy(name))));
        }
        let Some(origin) = self.own_origins(holder, name)?.pop() else {
            return Some(Marks::default());
        };
        let docs = self.docs(&origin.path);
        files.push(origin.path);
        let Some(block) = docs.before(origin.line) else {
            return Some(Marks::default());
        };
        let doc = docs.doc(block);
        Some(Marks { access: doc.access, deprecated: doc.deprecated.clone(), files })
    }

    /// The marks of a global path. A library can describe what the host defines, so the
    /// definition that gives the type says who may use it. Any of them can say that it is old.
    fn global_marks(&self, path: &str) -> Marks {
        let deprecated = self.global_origins(path).into_iter().find_map(|origin| {
            let docs = self.docs(&origin.path);
            docs.doc(docs.before(origin.line)?).deprecated.clone()
        });
        let (file, access) = self.typed_by(path).unwrap_or_default();
        Marks { access, deprecated, files: vec![file] }
    }

    /// Whether the current file may use the field `name` of a value.
    pub(super) fn may_use(&self, t: &Type, name: &[u8]) -> bool {
        let file = self.current();
        let is_heir = |holder: &Type| {
            let Kind::Class(ancestor, _) = &holder.kind else {
                return false;
            };
            let declared = file.docs.declarations();
            let mut classes = declared.iter().filter_map(|one| self.declared(&one.name, Vec::new()));
            classes.any(|class| self.extends(&class, ancestor))
        };
        let may_use = |holder: &Type| {
            let marks = self.own_marks(holder, name)?;
            Some(match marks.access {
                None => true,
                _ if marks.files.contains(&file.path) => true,
                Some(Access::Private) => false,
                Some(Access::Protected) => is_heir(holder),
            })
        };
        self.in_each_holder(t, &may_use).into_iter().all(|may_use| may_use)
    }

    /// What `@deprecated` says about the field `name` of a value.
    pub(super) fn deprecation(&self, t: &Type, name: &[u8]) -> Option<String> {
        let found = self.in_each_holder(t, &|holder| self.own_marks(holder, name).map(|marks| marks.deprecated));
        found.into_iter().flatten().next()
    }
}
