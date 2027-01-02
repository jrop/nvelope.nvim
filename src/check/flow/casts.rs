//! Casts that claim more than the code proves.
use crate::builtin;
use crate::check::types::{Basic, Intrinsic, Kind as TypeKind, Type};
use crate::check::{Checker, Code, Level};
use crate::parser::{Edit, Kind, NodeId, Span};
use crate::types::docs::{DocCast, InlineCast};

/// A name for the project's types module in a file.
struct TypesModule {
    name: String,
    /// The `require` that the file still needs.
    import: Option<Edit>,
}

impl Checker {
    /// Whether a cast says something about its value that the code does not prove.
    fn claims(&self, from: &Type, to: &Type) -> bool {
        let is_silent = to.is_any() || to.is_unknown();
        let Basic { any, any_table, any_function, table, .. } = self.basic();
        // An `any` passes for each type, and a test for a table or a function proves only that.
        let passes = |member: &Type| {
            member == any || member == any_function || member == any_table && !self.members(to).contains(table)
        };
        !is_silent && (!self.reads_fit(from, to) || self.members(from).iter().any(passes))
    }

    /// Reports a cast at `span` that claims more than the code proves.
    pub(super) fn check_claim(&self, span: Span, from: &Type, to: &Type, fix: impl FnOnce() -> Option<Vec<Edit>>) {
        if self.is_quiet() || !self.claims(from, to) || !self.is_hand_written(self.below_root(&self.current().path)) {
            return;
        }
        let is_on = self.libraries.levels.of(Code::UncheckedCast) != Level::Off;
        let message = || {
            let advice = if self.can_check(to) { "; `types.check` tests it" } else { "" };
            format!("nothing proves that the value has the type `{}`{advice}", self.show(to))
        };
        self.report_at(span, Code::UncheckedCast, message, || if is_on { fix() } else { None });
    }

    /// Whether a check can test the whole type. It sees no signature, and a type parameter is gone
    /// when the code runs.
    fn can_check(&self, t: &Type) -> bool {
        self.members(t).iter().all(|member| !member.is_var() && member.function().is_none())
    }

    /// Whether a check of the type reads no table, so it costs little and has one meaning.
    fn is_plain(&self, t: &Type) -> bool {
        let is_plain = |member: &Type| {
            use TypeKind::*;
            matches!(member.kind, Nil | Boolean | Number | Integer | String | Literal(_))
        };
        self.members(t).iter().all(is_plain)
    }

    /// The edits that write a check instead of the cast after `node`.
    pub(super) fn check_after(&self, node: NodeId, to: &Type, cast: &InlineCast) -> Option<Vec<Edit>> {
        let file = self.current();
        let types = self.types_module_for(to, node)?;
        let (value, comment) = (file.tree().span(node), file.docs.comments[cast.comment].span);
        let open = Edit { start: value.start, end: value.start, text: format!("{}.check(", types.name).into_bytes() };
        let close = Edit { start: value.end, end: comment.end, text: format!(", {})", quoted(&cast.value.text)?).into_bytes() };
        Some([open, close].into_iter().chain(types.import).collect())
    }

    /// The edits that write a check instead of a `@cast` above `statement`.
    pub(super) fn check_above(&self, statement: NodeId, to: &Type, cast: &DocCast) -> Option<Vec<Edit>> {
        let file = self.current();
        let docs = &file.docs;
        let [step] = &cast.steps[..] else { return None };
        let written = step.value.as_ref().filter(|_| step.sign.is_none())?;
        let statement_span = file.tree().span(statement);
        // Lua would read a bracket below the check as another call.
        let is_call = docs.source[statement_span.start as usize] == b'(';
        let block = &docs.blocks[docs.before(statement_span.line)?];
        let is_cast = |comment: usize| docs.comments[comment].tag(&docs.source) == "cast";
        if is_call || !(block.comments.start..cast.comment).all(is_cast) {
            return None;
        }
        let types = self.types_module_for(to, statement)?;
        let span = docs.comments[cast.comment].span;
        let text = format!("{}.check({}, {})", types.name, cast.name.name, quoted(&written.text)?).into_bytes();
        Some(std::iter::once(Edit { start: span.start, end: span.end, text }).chain(types.import).collect())
    }

    /// The types module that can check a plain type at `node`.
    fn types_module_for(&self, to: &Type, node: NodeId) -> Option<TypesModule> {
        const NAME: &str = "types";
        let file = self.current();
        let is_script = file.path.ends_with(".build.lua");
        if !self.is_plain(to) || !file.is_shipped || is_script {
            return None;
        }
        let module = self.types_module()?;
        let tree = file.tree();
        let required = |statement: &NodeId| {
            let Kind::Local { names, values, .. } = tree.kind(*statement) else { return None };
            let Kind::Call { left, arguments, .. } = tree.kind(*values.items.first()?) else { return None };
            let is_require = file.learned.intrinsic(*left) == Some(Intrinsic::Require);
            let module = arguments.items.first().filter(|_| is_require)?;
            Some((*names.items.first()?, tree.string_value(*module)?))
        };
        let statements = tree.statements(tree.body());
        let known = statements.iter().filter_map(required).find(|(_, id)| id == module.as_bytes());
        if let Some((name, _)) = known {
            let is_visible = self.frame().names.borrow().get(tree.node_text(name)) == self.binding(name);
            return is_visible.then(|| TypesModule { name: file.text(name), import: None });
        }
        let is_taken = file.source.names.variables.iter().any(|variable| *variable.name == *NAME.as_bytes());
        let above = statements.iter().take_while(|statement| required(statement).is_some()).last();
        let end_of_line = |start: u32| {
            let rest = &tree.source[start as usize..];
            start + rest.iter().position(|byte| *byte == b'\n').unwrap_or(rest.len()) as u32
        };
        let start = above.map_or(0, |statement| end_of_line(tree.span(*statement).end));
        if is_taken || start > tree.span(node).start {
            return None;
        }
        let line = format!("local {NAME} = require '{module}'");
        let text = if above.is_some() { format!("\n{line}") } else { format!("{line}\n") };
        Some(TypesModule { name: NAME.to_string(), import: Some(Edit { start, end: start, text: text.into_bytes() }) })
    }

    /// The module that the project's only types script writes.
    fn types_module(&self) -> Option<String> {
        let own = self.own();
        let mut modules = own.paths.iter().filter_map(|path| {
            let module = self.below_root(path).strip_prefix("lua/")?.strip_suffix(".build.lua")?;
            let source = self.text(path);
            let is_types = String::from_utf8_lossy(&source).contains(builtin::TYPES.name);
            is_types.then(|| module.strip_suffix("/init").unwrap_or(module).replace('/', "."))
        });
        modules.next().filter(|_| modules.next().is_none())
    }
}

/// A type as a Lua string, unless it has both kinds of quotes.
fn quoted(text: &str) -> Option<String> {
    let quote = ['\'', '"'].into_iter().find(|quote| !text.contains(*quote))?;
    (!text.contains('\\')).then(|| format!("{quote}{text}{quote}"))
}
