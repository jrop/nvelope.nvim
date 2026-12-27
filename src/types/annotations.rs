//! Gathers the classes and aliases that the annotations of Lua sources declare.
use super::docs::SourceDocs;
use super::syntax::{self, Type, TypeParam};
use std::collections::BTreeMap;

pub struct Field {
    pub field: syntax::Field,
    /// `<path>:<line>`.
    pub place: String,
}

pub struct Class {
    pub type_params: Vec<TypeParam>,
    /// Such as `exact` in `---@class (exact) Name`.
    pub modifiers: Vec<String>,
    pub parents: Vec<Type>,
    pub fields: Vec<Field>,
    pub place: String,
}

pub struct Alias {
    pub type_params: Vec<TypeParam>,
    /// One per alternative.
    pub types: Vec<Type>,
    pub place: String,
}

#[derive(Default)]
pub struct Index {
    pub classes: BTreeMap<String, Class>,
    pub aliases: BTreeMap<String, Alias>,
}

/// Reads sources by path. A class declared again, in the same file or in another, adds to the
/// first one. The first declaration of an alias wins.
pub fn scan(sources: &BTreeMap<String, Vec<u8>>) -> Index {
    let mut index = Index::default();
    for (path, source) in sources {
        let place = |line: u32| format!("{path}:{line}");
        let docs = SourceDocs::new(source[..].into());
        for doc in (0..docs.blocks.len()).map(|block| docs.doc(block)) {
            for declared in &doc.classes {
                let class = index.classes.entry(declared.name.clone()).or_insert_with(|| Class {
                    type_params: Vec::new(),
                    modifiers: Vec::new(),
                    parents: Vec::new(),
                    fields: Vec::new(),
                    place: place(declared.line),
                });
                if class.type_params.is_empty() {
                    class.type_params = declared.params.clone();
                }
                class.modifiers.extend(declared.modifiers.iter().cloned());
                class.parents.extend(declared.parents.iter().cloned());
                let fields = declared.fields.iter();
                class.fields.extend(fields.map(|field| Field { field: field.field.clone(), place: place(field.line) }));
            }
            for declared in &doc.aliases {
                index.aliases.entry(declared.name.clone()).or_insert_with(|| Alias {
                    type_params: declared.params.clone(),
                    types: declared.types.clone(),
                    place: place(declared.line),
                });
            }
        }
    }
    index
}
