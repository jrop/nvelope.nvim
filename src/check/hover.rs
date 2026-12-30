//! Says what each name in a file holds, as the check sees it at that place.
use super::program::File;
use super::signals::Query;
use super::types::{Kind as TypeKind, Pack, Type, key_text};
use super::Checker;
use crate::parser::{Kind, NodeId, Tree};
use crate::types::docs::{Doc, SourceDocs};
use crate::types::syntax::{self, TokenType, TypeKind as Written};
use std::collections::HashSet;
use std::rc::Rc;

/// How many fields of a table hover lists.
const MOST_FIELDS: usize = 20;

fn name_of(tree: &Tree, node: NodeId) -> String {
    let named = match tree.kind(node) {
        Kind::Index { right, .. } if tree.name_of(*right).is_some() => *right,
        _ => node,
    };
    String::from_utf8_lossy(tree.node_text(named)).into_owned()
}

/// The text of a block of comments, up to the first tag.
fn text_of(docs: &SourceDocs, block: usize) -> String {
    let comments = docs.comments[docs.blocks[block].comments.clone()].iter();
    let lines = comments.take_while(|comment| comment.tag(&docs.source).is_empty()).map(|comment| {
        let text = String::from_utf8_lossy(&docs.source[comment.span.range()]).into_owned();
        let text = text.strip_prefix("---").unwrap_or(&text);
        text.strip_prefix(' ').unwrap_or(text).to_string()
    });
    lines.collect::<Vec<_>>().join("\n").trim().to_string()
}

/// The type that is written after a name, such as `string` in `name?: string`, and whether a
/// `?` marks the name.
fn written_after<'a>(docs: &SourceDocs, doc: &'a Doc, end: usize) -> Option<(&'a syntax::Type, bool)> {
    let mut found: Option<&syntax::Type> = None;
    for written in &doc.written {
        written.each(&mut |node| {
            if node.start >= end && found.is_none_or(|found| node.start < found.start) {
                found = Some(node);
            }
        });
    }
    let found = found?;
    let between = docs.source[end..found.start].trim_ascii();
    matches!(between, b"" | b"?" | b":" | b"?:").then_some((found, between.starts_with(b"?")))
}

fn markdown(code: &str, text: &str) -> String {
    let code = format!("```lua\n{code}\n```");
    if text.is_empty() { code } else { format!("{code}\n\n{text}") }
}

/// How to write a tag, and what it says.
fn meaning_of(tag: &str) -> Option<(&'static str, &'static str)> {
    Some(match tag {
        "alias" => (
            "@alias <name> <type>",
            "Gives a type a name. Lines that start with `|` below it add alternatives.",
        ),
        "as" => ("@as <type>", "The value before the comment has this type."),
        "async" => ("@async", "The function may suspend the coroutine that calls it."),
        "cast" => (
            "@cast <name> [+|-]<type>",
            "The variable has this type from here on. `+` adds a type, and `-` removes one.",
        ),
        "class" => (
            "@class [(exact)] <name>[: <parent>]",
            "Declares a class. The `@field` lines below it are its fields.",
        ),
        "deprecated" => (
            "@deprecated [<text>]",
            "Code should not use the function any more. The text can say what to use instead.",
        ),
        "diagnostic" => ("@diagnostic disable[-line|-next-line][: <code>]", "Hides findings of the check."),
        "enum" => ("@enum [(key)] <name>", "Declares a type of the values in the table below, or of its keys."),
        "field" => ("@field [<access>] <name>[?] <type>", "Declares a field of the class above."),
        "generic" => (
            "@generic <name>[: <type>]",
            "Declares a type parameter of the function. Each call finds its type.",
        ),
        "intrinsic" => ("@intrinsic <name>", "The function does the same as a function that the check knows."),
        "module" => ("@module '<name>'", "The value is what the module returns."),
        "nodiscard" => ("@nodiscard", "A call has to use what the function returns."),
        "operator" => (
            "@operator <name>[(<type>)]: <type>",
            "Says what an operator, such as `add`, gives for the class above.",
        ),
        "overload" => ("@overload fun(<params>): <type>", "Another way to call the function or the class."),
        "package" | "private" => ("@private", "Only the files that declare the class may use it."),
        "param" => (
            "@param <name>[?] <type> [<text>]",
            "The type of a parameter. A call can leave out one with a `?`.",
        ),
        "protected" => ("@protected", "Only the files that declare the class, or one that extends it, may use it."),
        "return" => ("@return <type> [<name>] [<text>]", "The type of a value that the function returns."),
        "return_cast" => ("@return_cast <param> <type>", "The argument has this type when the function returns true."),
        "return_overload" => ("@return_overload <type>, <type>", "Types that the function returns together."),
        "runs_code" => (
            "@runs_code",
            "The function runs other code, so a call forgets what the check knew about fields.",
        ),
        "shares_name" => ("@shares_name <param>", "The argument names something for the whole session."),
        "type" => ("@type <type>", "The type of the variable or the field below."),
        "writes" => (
            "@writes <param> [or <param>]",
            "The function changes that table, so the table cannot be read-only.",
        ),
        _ => return None,
    })
}

impl Checker {
    /// A file of the project, by its path below the root, once it is known what its names
    /// hold.
    pub(super) fn read(&self, path: &str) -> Rc<File> {
        let file = self.file(&self.full_path(path));
        self.check_file(&file);
        file
    }

    /// Reads a file before something asks about it.
    pub fn prepare(&self, path: &str) {
        self.read(path);
    }

    /// The type as code, on one line. A function says what its body returns.
    pub(super) fn signature_of(&self, t: &Type) -> String {
        let Some(mut function) = t.function().map(|function| function.clone()) else { return self.show(t) };
        let rets = self.returns(t);
        let count = rets.iter().map(|pack| pack.items.len()).max().unwrap_or(0);
        let items = (0..count).map(|i| self.at(&rets, i)).collect();
        let rest = rets.iter().find_map(|pack| pack.rest.clone());
        function.rets = Some(Rc::new(vec![Pack { items, rest }]));
        function.is_async = self.suspends(t, &mut HashSet::new());
        self.show(&self.new_fn(function))
    }

    /// The type as code. A table lists its fields, one on each line.
    fn description(&self, t: &Type) -> String {
        if !matches!(t.kind, TypeKind::Class(..) | TypeKind::Shape(_)) {
            return self.signature_of(t);
        }
        let fields = self.fields(t).unwrap_or_default();
        if fields.is_empty() {
            return self.show(t);
        }
        let mut lines: Vec<String> = Vec::new();
        for (name, field) in fields.iter().take(MOST_FIELDS) {
            let mark = if field.optional { "?" } else { "" };
            lines.push(format!("  {}{mark}: {},", key_text(name), self.show(&field.ty)));
        }
        if fields.len() > MOST_FIELDS {
            lines.push("  ...".into());
        }
        let head = t.class().map(|_| self.show(t) + " ").unwrap_or_default();
        format!("{head}{{\n{}\n}}", lines.join("\n"))
    }

    /// The text above a function, up to the first tag.
    pub(super) fn text_above(&self, t: &Type) -> String {
        let Some(body) = t.body() else { return String::new() };
        let docs = &body.file.docs;
        let block = docs.before(body.file.tree().span(body.node).line);
        block.map(|block| text_of(docs, block)).unwrap_or_default()
    }

    /// The type that a comment declares as `name`, and the text above it.
    fn describe_declared(&self, name: &str) -> Option<(Type, String)> {
        let found = self.declarations(name);
        let params = found.class.borrow().as_ref().map(|class| class.params.clone());
        let params = params.or_else(|| found.alias.borrow().as_ref().map(|alias| alias.params.clone()))?;
        Some((self.declared(name, params)?, self.text_above_type(name)))
    }

    fn text_above_type(&self, name: &str) -> String {
        for path in self.listed(Query::Names, name).iter() {
            let found = self.find_declaration(path, name);
            let mut texts = found.blocks.iter().map(|block| text_of(&found.docs, *block));
            if let Some(text) = texts.find(|text| !text.is_empty()) {
                return text;
            }
        }
        String::new()
    }

    /// The type of a variable, such as `box.name`, where the code uses it first after a cast.
    fn type_after_cast(&self, file: &File, name: &str, end: usize) -> Option<Type> {
        let tree = file.tree();
        let known = file.learned.names.borrow();
        let start = |node: NodeId| tree.span(node).start as usize;
        let uses = known.iter().filter(|(node, _)| {
            start(**node) >= end && tree.dotted(**node).is_some_and(|(path, _)| path == name.as_bytes())
        });
        uses.min_by_key(|(node, _)| start(**node)).map(|(_, t)| t.clone())
    }

    /// Markdown about the word at the byte `at` of an annotation.
    fn hover_word(&self, file: &File, comment: usize, at: usize) -> Option<String> {
        let docs = &file.docs;
        let block = docs.blocks.iter().position(|block| block.comments.contains(&comment))?;
        let doc = docs.doc(block);
        let word = doc.words.iter().find(|word| word.range.contains(&at))?;
        let start = word.range.start;
        let name = String::from_utf8_lossy(&docs.source[word.range.clone()]).into_owned();
        let (_, vars) = self.type_vars(&doc.type_params, None);
        if word.kind != TokenType::Type {
            let is_parameter = docs.comments[comment].pos == start
                || doc.param_names.iter().any(|param| param.start == start);
            let t = match written_after(docs, doc, word.range.end) {
                Some((written, is_optional)) => self.optional_if(self.resolve(written, &vars), is_optional),
                None if word.kind == TokenType::Variable => self.type_after_cast(file, &name, word.range.end)?,
                // A tag such as `@writes` names a parameter that `@param` gives a type.
                None if is_parameter => {
                    let param = doc.params.get(&name)?;
                    self.optional_if(self.resolve(&param.value, &vars), param.optional)
                }
                None => return None,
            };
            return Some(markdown(&format!("{name}: {}", self.description(&t)), ""));
        }
        if let Some(TypeKind::Var { bound, .. }) = vars.get(&name).map(|var| &var.kind) {
            let bound = bound.borrow().as_ref().map(|bound| format!(": {}", self.show(bound)));
            return Some(markdown(&(name + &bound.unwrap_or_default()), ""));
        }
        if !self.is_type(&name) {
            return None;
        }
        let mut used = None;
        for written in &doc.written {
            written.each(&mut |node| {
                if node.start == start && matches!(node.kind, Written::Name { .. }) {
                    used = Some(self.resolve(node, &vars));
                }
            });
        }
        let (t, text) = match used {
            Some(used) => (used, self.text_above_type(&name)),
            None => self.describe_declared(&name)?,
        };
        let shown = self.description(&t);
        let rest = shown.strip_prefix(&*name);
        let says_name = rest.is_some_and(|rest| !rest.starts_with(|next: char| next.is_ascii_alphanumeric()));
        Some(markdown(&if says_name { shown } else { format!("{name} = {shown}") }, &text))
    }

    /// Markdown about the tag, the type, or the name at the byte `at` of a comment.
    fn hover_in_comment(&self, file: &Rc<File>, comment: usize, at: usize) -> Option<String> {
        let docs = &file.docs;
        if docs.comments[comment].tag_range().contains(&at) {
            let (form, meaning) = meaning_of(docs.comments[comment].tag(&docs.source))?;
            return Some(markdown(form, meaning));
        }
        self.seen_from(file, || self.hover_word(file, comment, at))
    }

    /// Markdown about the name at the byte `at` of a file.
    pub fn hover(&self, path: &str, at: usize) -> Option<String> {
        let file = self.read(path);
        let comments = &file.docs.comments;
        if let Some(comment) = comments.iter().position(|comment| comment.span.range().contains(&at)) {
            return self.hover_in_comment(&file, comment, at);
        }
        let tree = file.tree();
        let names = file.learned.names.borrow().clone();
        // The smallest name wins, such as `box` in `box.name`.
        let holds = |node: &NodeId| {
            let is_name = matches!(tree.kind(*node), Kind::Name { .. } | Kind::Index { .. });
            is_name && tree.span(*node).range().contains(&at)
        };
        let best = *names.keys().filter(|node| holds(node)).min_by_key(|node| (tree.span(**node).range().len(), node.0))?;
        let t = &names[&best];
        self.seen_from(&file, || {
            Some(markdown(&format!("{}: {}", name_of(tree, best), self.description(t)), &self.text_above(t)))
        })
    }
}
