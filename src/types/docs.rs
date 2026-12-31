//! Reads the annotation comments of a source, and finds which line of code each one is about.
//! Everything that needs an annotation reads it from here: the lexer finds the comments, so
//! text in a string never counts as one.
use super::syntax::{self, Field, FieldKey, Type, TokenType, TypeKind, TypeParam, Word, is_blank, is_word, skip, word};
use crate::parser::{Edit, Lines, Outline, Span, Trivia, outline};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::sync::{Arc, OnceLock};

/// Whether a source only describes code that is somewhere else: it opens with `---@meta`.
pub fn only_declares(source: &[u8]) -> bool {
    let tag = source.strip_prefix(b"---").and_then(|rest| rest.trim_ascii_start().strip_prefix(b"@meta"));
    tag.is_some_and(|rest| rest.first().is_none_or(u8::is_ascii_whitespace))
}

/// One comment that holds an annotation, or a `---` line of text.
#[derive(Clone, Debug)]
pub struct Comment {
    pub span: Span,
    /// Where the tag is, such as `param` in `--- @param x string`. It is empty without one.
    tag: Range<usize>,
    /// Where the text after the tag starts.
    pub pos: usize,
}

/// Who may use a field that is not for everyone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Access {
    /// The files that declare its class.
    Private,
    /// Those, and the files that declare a class which extends it.
    Protected,
}

impl Access {
    /// What `private`, `package`, or `protected` says.
    fn new(word: &str) -> Option<Access> {
        match word {
            "private" | "package" => Some(Access::Private),
            "protected" => Some(Access::Protected),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct DocField {
    pub line: u32,
    pub access: Option<Access>,
    /// Where its name starts in the source.
    pub start: usize,
    pub field: Field,
    /// What the line says after the type.
    pub text: String,
}

impl DocField {
    /// Its name, unless its key is a type or a number.
    pub fn name(&self) -> Option<&[u8]> {
        match &self.field.key {
            FieldKey::Literal(syntax::Literal::String(name)) => Some(name),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Operator {
    pub name: String,
    pub operand: Option<Type>,
    pub result: Type,
}

#[derive(Clone, Debug)]
pub struct DocClass {
    pub name: String,
    pub line: u32,
    /// Where its name starts in the source.
    pub start: usize,
    /// Such as `exact` in `---@class (exact) Name`.
    pub modifiers: Vec<String>,
    pub params: Vec<TypeParam>,
    pub parents: Vec<Type>,
    pub fields: Vec<DocField>,
    pub overloads: Vec<Type>,
    pub operators: Vec<Operator>,
}

#[derive(Clone, Debug)]
pub struct DocAlias {
    pub name: String,
    pub line: u32,
    /// Where its name starts in the source.
    pub start: usize,
    pub params: Vec<TypeParam>,
    /// Its alternatives.
    pub types: Vec<Type>,
}

#[derive(Clone, Debug)]
pub struct DocEnum {
    pub name: String,
    /// Where its name starts in the source.
    pub start: usize,
    /// Whether its values are the keys of the table.
    pub keys: bool,
}

#[derive(Clone, Debug)]
pub struct DocParam {
    pub value: Type,
    pub optional: bool,
}

#[derive(Clone, Debug)]
pub struct DocReturn {
    pub value: Type,
    pub name: Option<String>,
}

/// One step of a cast, such as `+T`, `-T`, or `T`.
#[derive(Clone, Debug)]
pub struct CastStep {
    pub sign: Option<u8>,
    /// `None` in `+?` and `-?`, which are about nil.
    pub value: Option<Type>,
}

/// An example is `--- @cast x string, -nil`, which has two steps.
#[derive(Clone, Debug)]
pub struct DocCast {
    pub name: NamePlace,
    /// Its comment, in the list of the source.
    pub comment: usize,
    pub steps: Vec<CastStep>,
}

/// A name in a comment, and where it starts.
#[derive(Clone, Debug)]
pub struct NamePlace {
    pub name: String,
    pub start: usize,
}

/// What the tags of one block say.
#[derive(Clone, Debug, Default)]
pub struct Doc {
    pub classes: Vec<DocClass>,
    pub aliases: Vec<DocAlias>,
    pub enumeration: Option<DocEnum>,
    pub generics: Vec<TypeParam>,
    pub params: BTreeMap<String, DocParam>,
    pub returns: Vec<DocReturn>,
    pub return_overloads: Vec<Vec<DocReturn>>,
    pub return_cast: Option<(String, Type)>,
    pub overloads: Vec<Type>,
    pub types: Vec<Type>,
    pub casts: Vec<DocCast>,
    /// The parameters that tags name, in the order of the tags.
    pub param_names: Vec<NamePlace>,
    /// The `@param` tags whose parameter an earlier one describes.
    pub repeated_params: Vec<NamePlace>,
    /// Whether a tag describes a function.
    pub has_signature: bool,
    pub cast_to: Option<Type>,
    pub module: Option<String>,
    pub access: Option<Access>,
    /// Whether calling the function is only useful for what it returns.
    pub is_nodiscard: bool,
    /// What `@deprecated` says, such as what to use instead.
    pub deprecated: Option<String>,
    /// Whether the function may suspend the coroutine that calls it.
    pub is_async: bool,
    /// What the checker computes in place of what the annotations say, such as `append`.
    pub intrinsic: Option<NamePlace>,
    /// The parameter that names something for the whole session, such as an augroup.
    pub shares_name: Option<String>,
    /// Whether the function runs other code, which it does not name, before it returns.
    pub runs_code: bool,
    /// The parameters whose table the function may change: it changes the first one that a
    /// call gives.
    pub writes: Vec<String>,
    /// Every type in the comments, in source order.
    pub written: Vec<Type>,
    /// Every type parameter that a tag declares.
    pub type_params: Vec<TypeParam>,
    /// Every word and sign that is not a description.
    pub words: Vec<Word>,
}

/// One run of comment lines, or a comment beside code.
#[derive(Debug)]
pub struct Block {
    /// Its comments, in the list of the source.
    pub comments: Range<usize>,
    doc: OnceLock<Doc>,
}

/// A comment such as `--[[@as T]]`.
#[derive(Clone, Debug)]
pub struct InlineCast {
    pub value: Type,
    pub comment: usize,
}

pub struct SourceDocs {
    pub source: Arc<[u8]>,
    pub lines: Lines,
    pub comments: Vec<Comment>,
    /// Each dotted name that the source may define.
    pub definable: BTreeSet<Vec<u8>>,
    /// In source order.
    pub blocks: Vec<Block>,
    /// The block above each line.
    before: HashMap<u32, usize>,
    /// The block of the comment that ends each line of code.
    trailing: HashMap<u32, usize>,
    /// By where the code before the comment stops.
    pub casts: HashMap<usize, InlineCast>,
}

/// The edit that removes a comment, with its line when nothing else is on it.
pub fn without_comment(source: &[u8], comment: Span) -> Edit {
    let Range { start, mut end } = comment.range();
    let start = trim_end(source, start, is_blank);
    let owns_line = start == 0 || source[start - 1] == b'\n';
    if owns_line && source.get(end) == Some(&b'\n') {
        end += 1;
    }
    Edit { start: start as u32, end: end as u32, text: Vec::new() }
}

/// Where the bytes before `end` stop to be `removed`.
fn trim_end(source: &[u8], end: usize, removed: impl Fn(u8) -> bool) -> usize {
    end - source[..end].iter().rev().take_while(|byte| removed(**byte)).count()
}

/// The space characters of C.
fn is_space(byte: u8) -> bool {
    matches!(byte, b'\t'..=b'\r' | b' ')
}

/// Where the brackets that open at `pos` are closed again.
fn balanced(source: &[u8], pos: usize) -> Option<usize> {
    if source.get(pos) != Some(&b'(') {
        return None;
    }
    let mut depth = 0;
    for (i, byte) in source[pos..].iter().enumerate() {
        match byte {
            b'(' => depth += 1,
            b')' if depth == 1 => return Some(pos + i + 1),
            b')' => depth -= 1,
            _ => {}
        }
    }
    None
}

// ----------------------------------------------------------------------------
// Tags
// ----------------------------------------------------------------------------

/// The declaration that the lines below a tag go on with.
#[derive(PartialEq)]
enum Open {
    Nothing,
    Class,
    Alias,
}

struct Reader<'a> {
    source: &'a [u8],
    doc: Doc,
    open: Open,
    /// Where the last type that was read stops.
    consumed: usize,
}

impl<'a> Reader<'a> {
    fn new(source: &'a [u8]) -> Reader<'a> {
        Reader { source, doc: Doc::default(), open: Open::Nothing, consumed: 0 }
    }

    fn at(&self, pos: usize) -> Option<u8> {
        self.source.get(pos).copied()
    }

    /// Notes what some of the text is.
    fn note(&mut self, range: Range<usize>, kind: TokenType) {
        self.doc.words.push(Word { range, kind });
    }

    /// Notes the `?` at `pos`, when there is one, and says whether there is.
    fn is_optional(&mut self, pos: usize) -> bool {
        let found = self.at(pos) == Some(b'?');
        if found {
            self.note(pos..pos + 1, TokenType::Operator);
        }
        found
    }

    fn blanks(&self, pos: usize) -> usize {
        skip(self.source, pos, is_blank)
    }

    /// The word at `pos`, which also can start with a digit, and where it stops.
    fn text_of(&self, pos: usize, accepted: impl Fn(u8) -> bool) -> Option<(String, usize)> {
        let end = skip(self.source, pos, accepted);
        (end > pos).then(|| (syntax::text(self.source, pos, end), end))
    }

    /// Where the text after the blanks at `pos` starts, when there are blanks and text.
    fn text_after_blanks(&self, pos: usize) -> Option<usize> {
        let start = self.blanks(pos);
        let ends = matches!(self.at(start), Some(b'\r' | b'\n'));
        (start > pos && !ends).then_some(start)
    }

    /// Where the item after a comma starts.
    fn next_item(&self, pos: usize) -> Option<usize> {
        let comma = self.blanks(pos);
        (self.at(comma) == Some(b',')).then(|| self.blanks(comma + 1))
    }

    fn read_type(&mut self, pos: usize) -> (Type, usize) {
        let (read, end) = syntax::parse(self.source, pos, &mut self.doc.words);
        self.consumed = end;
        self.doc.written.push(read.clone());
        (read, end)
    }

    fn read_type_params(&mut self, pos: usize) -> (Vec<TypeParam>, usize) {
        let (params, end) = syntax::type_params(self.source, pos, &mut self.doc.words);
        self.consumed = end;
        self.doc.type_params.extend(params.iter().cloned());
        self.doc.written.extend(params.iter().filter_map(|param| param.bound.clone()));
        (params, end)
    }

    /// Types with names after them, such as `string? name, integer count`.
    fn list(&mut self, pos: usize) -> Vec<DocReturn> {
        let mut out = Vec::new();
        let mut next = Some(pos);
        while let Some(pos) = next {
            let (value, end) = self.read_type(pos);
            let start = self.blanks(end);
            let name_end = word(self.source, start, is_word).filter(|_| start > end);
            let name = match name_end {
                Some(name_end) => Some(syntax::text(self.source, start, name_end)),
                None => self.source[start..].starts_with(b"...").then(|| "...".to_string()),
            };
            out.push(DocReturn { value, name });
            next = self.next_item(skip(self.source, start, is_word));
        }
        out
    }

    /// The name of a declaration, such as `my.Box<T>` after `(exact)`, its type parameters,
    /// and where it stops.
    fn generic_name(&mut self, pos: usize) -> Option<(NamePlace, Vec<TypeParam>, usize)> {
        let brackets = balanced(self.source, pos);
        let start = brackets.map_or(pos, |end| self.blanks(end));
        let mut end = word(self.source, start, |byte| is_word(byte) || byte == b'.')?;
        end += usize::from(self.at(end) == Some(b'*'));
        let mut inside = pos;
        while let Some(stop) = brackets.filter(|stop| inside < *stop) {
            let modifier = inside..skip(self.source, inside, is_word).min(stop);
            inside = modifier.end + 1;
            if !modifier.is_empty() {
                self.note(modifier, TokenType::Keyword);
            }
        }
        self.note(start..end, TokenType::Type);
        let name = NamePlace { name: syntax::text(self.source, start, end), start };
        if self.at(end) != Some(b'<') {
            return Some((name, Vec::new(), end));
        }
        let (params, close) = self.read_type_params(end + 1);
        let bracket = self.blanks(close);
        let end = if self.at(bracket) == Some(b'>') { bracket + 1 } else { close };
        Some((name, params, end))
    }

    /// The parents in `: A, B`, which follow the name of a class.
    fn parents(&mut self, pos: usize) -> Vec<Type> {
        let colon = self.blanks(pos);
        if self.at(colon) != Some(b':') {
            return Vec::new();
        }
        self.list(self.blanks(colon + 1)).into_iter().map(|parent| parent.value).collect()
    }

    fn read_tag(&mut self, tag: &str, pos: usize, comment: usize, line: u32) {
        match tag {
            "class" => self.class(pos, line),
            "alias" => self.alias(pos, line),
            "enum" => {
                let keys = self.source[pos..].starts_with(b"(key)");
                let name = self.generic_name(pos);
                self.doc.enumeration = name
                    .map(|(place, ..)| DocEnum { name: place.name, start: place.start, keys })
                    .or(self.doc.enumeration.take());
            }
            "field" => self.field(pos, line),
            "cast" => self.cast(pos, comment),
            "generic" => {
                let (params, _) = self.read_type_params(pos);
                self.doc.generics.extend(params);
            }
            "param" => self.param(pos),
            "return" => {
                self.doc.has_signature = true;
                let returns = self.list(pos);
                self.doc.returns.extend(returns);
            }
            "return_overload" => {
                let returns = self.list(pos);
                self.doc.return_overloads.push(returns);
            }
            "return_cast" => {
                let Some((name, end)) = self.text_of(pos, is_word) else { return };
                self.note(pos..end, TokenType::Parameter);
                let start = self.blanks(end);
                if start > end {
                    self.doc.return_cast = Some((name, self.read_type(start).0));
                }
            }
            "overload" => {
                let (read, _) = self.read_type(pos);
                match self.open_class() {
                    Some(class) => class.overloads.push(read),
                    None => self.doc.overloads.push(read),
                }
            }
            "operator" => self.operator(pos),
            "as" => self.doc.cast_to = Some(self.read_type(pos).0),
            "module" => {
                let is_quote = |byte: u8| matches!(byte, b'"' | b'\'');
                let quoted = self.at(pos).is_some_and(is_quote);
                self.doc.module = None;
                if let Some((name, end)) = self.text_of(pos + 1, |byte| !is_quote(byte)).filter(|_| quoted) {
                    self.note(pos..end + 1, TokenType::String);
                    self.doc.module = Some(name);
                }
            }
            "private" | "package" | "protected" => self.doc.access = Access::new(tag),
            "deprecated" => {
                let end = skip(self.source, pos, |byte| byte != b'\n');
                self.doc.deprecated = Some(syntax::text(self.source, pos, end).trim().to_string());
            }
            "nodiscard" => self.doc.is_nodiscard = true,
            "intrinsic" => {
                if let Some((name, end)) = self.text_of(pos, |byte| is_word(byte) || byte == b'.') {
                    self.note(pos..end, TokenType::Function);
                    self.doc.intrinsic = Some(NamePlace { name, start: pos });
                }
            }
            "shares_name" => {
                let Some((name, end)) = self.text_of(pos, is_word) else { return };
                self.note(pos..end, TokenType::Parameter);
                self.doc.shares_name = Some(name.clone());
                self.doc.param_names.push(NamePlace { name, start: pos });
            }
            "runs_code" => self.doc.runs_code = true,
            "writes" => self.writes(pos),
            "async" => {
                self.doc.has_signature = true;
                self.doc.is_async = true;
            }
            "type" => {
                let types = self.list(pos).into_iter().map(|item| item.value);
                self.doc.types.extend(types);
            }
            _ if self.open == Open::Alias => self.alternative(pos),
            _ => {}
        }
    }

    fn open_class(&mut self) -> Option<&mut DocClass> {
        self.doc.classes.last_mut().filter(|_| self.open == Open::Class)
    }

    fn class(&mut self, pos: usize, line: u32) {
        let Some((NamePlace { name, start }, params, rest)) = self.generic_name(pos) else {
            return;
        };
        let brackets = balanced(self.source, pos).map_or(&[][..], |end| &self.source[pos..end]);
        let modifiers = brackets.split(|byte| !byte.is_ascii_alphabetic() && *byte != b'_');
        let modifiers = modifiers.filter(|word| !word.is_empty()).map(|word| syntax::text(word, 0, word.len()));
        let (modifiers, parents) = (modifiers.collect(), self.parents(rest));
        let (fields, overloads, operators) = (Vec::new(), Vec::new(), Vec::new());
        self.open = Open::Class;
        self.doc.classes.push(DocClass { name, line, start, modifiers, params, parents, fields, overloads, operators });
    }

    fn alias(&mut self, pos: usize, line: u32) {
        let Some((NamePlace { name, start }, params, rest)) = self.generic_name(pos) else {
            return;
        };
        let types = self.text_after_blanks(rest).map(|pos| self.read_type(pos).0).into_iter().collect();
        self.open = Open::Alias;
        self.doc.aliases.push(DocAlias { name, line, start, params, types });
    }

    /// A line of an alias below its tag, such as `| 'a' # why`.
    fn alternative(&mut self, pos: usize) {
        if self.at(pos) != Some(b'|') {
            return;
        }
        let mark = pos + 1 + usize::from(matches!(self.at(pos + 1), Some(b'>' | b'+')));
        self.note(pos..mark, TokenType::Operator);
        let (read, _) = self.read_type(self.blanks(mark));
        self.doc.aliases.last_mut().expect("an alias is open").types.push(read);
    }

    fn field(&mut self, mut pos: usize, line: u32) {
        if self.open != Open::Class {
            return;
        }
        let access_end = skip(self.source, pos, |byte| byte.is_ascii_alphabetic());
        let first = syntax::text(self.source, pos, access_end);
        let mut access = Access::new(&first);
        if (access.is_some() || first == "public") && self.blanks(access_end) > access_end {
            self.note(pos..access_end, TokenType::Keyword);
            pos = self.blanks(access_end);
        } else {
            access = None;
        }
        let mut start = pos;
        let (field, end) = if let Some(end) = word(self.source, pos, |byte| is_word(byte) || byte == b'.') {
            let key = FieldKey::Literal(syntax::Literal::String(self.source[pos..end].to_vec()));
            self.note(pos..end, TokenType::Property);
            let optional = self.is_optional(end);
            let (value, end) = self.read_type(self.blanks(end + usize::from(optional)));
            (Field { key, optional, value }, end)
        } else if self.at(pos) == Some(b'[') {
            start = pos + 1 + usize::from(matches!(self.at(pos + 1), Some(b'"' | b'\'')));
            let (key, end) = self.read_type(pos + 1);
            let bracket = self.blanks(end);
            let is_closed = self.at(bracket) == Some(b']');
            let optional = is_closed && self.is_optional(bracket + 1);
            let start = if is_closed { self.blanks(bracket + 1 + usize::from(optional)) } else { end };
            let (value, end) = self.read_type(start);
            (Field { key: key.into(), optional, value }, end)
        } else {
            return;
        };
        let line_end = skip(self.source, end, |byte| byte != b'\n');
        let text = syntax::text(self.source, end, line_end).trim().to_string();
        self.open_class().expect("a class is open").fields.push(DocField { line, access, start, field, text });
    }

    fn cast(&mut self, pos: usize, comment: usize) {
        let Some((name, end)) = self.text_of(pos, |byte| is_word(byte) || byte == b'.') else { return };
        self.note(pos..end, TokenType::Variable);
        let mut steps = Vec::new();
        let mut next = Some(self.blanks(end)).filter(|start| *start > end);
        while let Some(pos) = next {
            let sign = self.at(pos).filter(|byte| matches!(byte, b'+' | b'-'));
            let is_nil = sign.is_some() && self.at(pos + 1) == Some(b'?');
            if sign.is_some() {
                self.note(pos..pos + 1 + usize::from(is_nil), TokenType::Operator);
            }
            let end = if is_nil {
                steps.push(CastStep { sign, value: None });
                pos + 2
            } else {
                let (value, end) = self.read_type(pos + usize::from(sign.is_some()));
                steps.push(CastStep { sign, value: Some(value) });
                end
            };
            next = self.next_item(end);
        }
        self.doc.casts.push(DocCast { name: NamePlace { name, start: pos }, comment, steps });
    }

    fn param(&mut self, pos: usize) {
        let Some((name, end)) = self.text_of(pos, |byte| is_word(byte) || byte == b'.') else { return };
        self.note(pos..end, TokenType::Parameter);
        self.doc.has_signature = true;
        self.doc.param_names.push(NamePlace { name: name.clone(), start: pos });
        let optional = self.is_optional(end);
        if self.doc.params.contains_key(&name) {
            self.doc.repeated_params.push(NamePlace { name: name.clone(), start: pos });
        }
        if let Some(start) = self.text_after_blanks(end + usize::from(optional)) {
            let (value, _) = self.read_type(start);
            self.doc.params.insert(name, DocParam { value, optional });
        }
    }

    /// Such as `add(integer): string` or `len: integer`.
    fn operator(&mut self, pos: usize) {
        let name_end = skip(self.source, pos, |byte| byte.is_ascii_alphabetic());
        let brackets = balanced(self.source, name_end);
        let colon = brackets.filter(|end| self.at(*end) == Some(b':')).unwrap_or_else(|| self.blanks(name_end));
        if name_end == pos || self.at(colon) != Some(b':') {
            return;
        }
        self.note(pos..name_end, TokenType::Function);
        let has_operand =
            self.at(name_end) == Some(b'(') && !matches!(self.at(name_end + 1), Some(b'(' | b')'));
        let operand = has_operand.then(|| self.read_type(name_end + 1).0);
        let (result, _) = self.read_type(self.blanks(colon + 1));
        let name = syntax::text(self.source, pos, name_end);
        if let Some(class) = self.open_class() {
            class.operators.push(Operator { name, operand, result });
        }
    }

    /// Such as `a or b`.
    fn writes(&mut self, mut pos: usize) {
        while let Some((name, end)) = self.text_of(pos, is_word) {
            self.note(pos..end, TokenType::Parameter);
            self.doc.writes.push(name.clone());
            self.doc.param_names.push(NamePlace { name, start: pos });
            let or = self.blanks(end);
            let next = self.blanks(or + 2);
            if or == end || !self.source[or..].starts_with(b"or") || next == or + 2 {
                return;
            }
            self.note(or..or + 2, TokenType::Keyword);
            pos = next;
        }
    }
}

// ----------------------------------------------------------------------------
// Sources
// ----------------------------------------------------------------------------

/// A type that a comment declares, by name only, which is much less work than to read all of
/// it.
#[derive(Debug, PartialEq)]
pub struct Declared {
    pub name: String,
    pub parents: Vec<Type>,
}

impl Comment {
    pub fn tag<'a>(&self, source: &'a [u8]) -> &'a str {
        std::str::from_utf8(&source[self.tag.clone()]).expect("a tag holds only letters and _")
    }

    /// Where the tag is, with its `@`. It is empty without a tag.
    pub fn tag_range(&self) -> Range<usize> {
        self.tag.start - usize::from(!self.tag.is_empty())..self.tag.end
    }

    /// Nothing for a plain comment. The second value says whether it is a `---` line, not
    /// `--[[@…]]`.
    fn new(source: &[u8], Trivia { span, .. }: &Trivia) -> Option<(Comment, bool)> {
        let start = span.start as usize;
        let is_line = source[start..].starts_with(b"---");
        let body = if is_line {
            skip(source, start + 3, is_blank)
        } else {
            let bracket = skip(source, start + 3, |byte| byte == b'=');
            let is_long = source[start..].starts_with(b"--[") && source.get(bracket) == Some(&b'[');
            let body = skip(source, bracket + 1, is_blank);
            if !is_long || source.get(body) != Some(&b'@') {
                return None;
            }
            body
        };
        let mut tag = body..body;
        if source.get(body) == Some(&b'@') {
            tag = body + 1..skip(source, body + 1, |byte| byte.is_ascii_alphabetic() || byte == b'_');
        }
        let pos = if tag.is_empty() { body } else { skip(source, tag.end, is_blank) };
        Some((Comment { span: *span, tag, pos }, is_line))
    }
}

/// Where the code after `start` begins, past blank space and every comment in `all`.
fn code_after(source: &[u8], start: u32, all: &[Trivia]) -> usize {
    let mut place = skip(source, start as usize, is_space);
    while let Ok(comment) = all.binary_search_by_key(&place, |comment| comment.span.start as usize) {
        place = skip(source, all[comment].span.end as usize, is_space);
    }
    place
}

impl SourceDocs {
    pub fn new(source: Arc<[u8]>) -> SourceDocs {
        let Outline { comments, definable, lines } = outline(&source);
        let mut out = SourceDocs {
            source: source.clone(),
            lines,
            comments: Vec::new(),
            definable,
            blocks: Vec::new(),
            before: HashMap::new(),
            trailing: HashMap::new(),
            casts: HashMap::new(),
        };
        let mut above: Option<usize> = None;
        for trivia in &comments {
            let Some((comment, is_line)) = Comment::new(&source, trivia) else { continue };
            let (start, line) = (comment.span.start as usize, comment.span.line);
            let line_start = start + 1 - comment.span.column as usize;
            let owns_line = is_line && source[line_start..start].iter().all(|byte| is_space(*byte));
            let id = out.comments.len();
            out.comments.push(comment);
            if owns_line {
                if let Some(above) = above.filter(|above| out.continues(*above, id, &comments)) {
                    out.blocks[above].comments.end = id + 1;
                    continue;
                }
                above = Some(out.blocks.len());
            }
            let block = out.blocks.len();
            out.blocks.push(Block { comments: id..id + 1, doc: OnceLock::new() });
            if owns_line {
                continue;
            }
            let tag = out.comments[id].tag(&source);
            if is_line && !tag.is_empty() {
                out.trailing.insert(line, block);
            }
            if tag == "as"
                && let Some(value) = out.doc(block).cast_to.clone()
            {
                out.casts.insert(trim_end(&source, start, is_space), InlineCast { value, comment: id });
            }
        }
        out.find_code_below(&source, &comments);
        out
    }

    fn casts_variable(&self, block: usize) -> bool {
        self.comments[self.blocks[block].comments.clone()].iter().any(|comment| comment.tag(&self.source) == "cast")
    }

    /// Whether the comment line `id` belongs to the block above it. A cast is about the code
    /// that follows, also after a blank line.
    fn continues(&self, above: usize, id: usize, all: &[Trivia]) -> bool {
        let last = &self.comments[self.blocks[above].comments.end - 1].span;
        let span = &self.comments[id].span;
        if self.casts_variable(above) {
            return code_after(&self.source, last.end, all) >= span.end as usize;
        }
        let between = &self.source[last.end as usize..span.start as usize];
        between.iter().all(|byte| is_space(*byte)) && span.line == last.line + 1
    }

    fn find_code_below(&mut self, source: &[u8], all: &[Trivia]) {
        for block in 0..self.blocks.len() {
            let last = &self.comments[self.blocks[block].comments.end - 1].span;
            let line_start = last.start as usize + 1 - last.column as usize;
            let is_beside = source[line_start..last.start as usize].iter().any(|byte| !is_space(*byte));
            if is_beside || !source[last.start as usize..].starts_with(b"---") {
                continue;
            }
            let code = self.casts_variable(block).then(|| code_after(source, last.end, all));
            let below = code.filter(|code| *code < source.len());
            let below = below.map_or(last.line + 1, |code| self.lines.position(code).0);
            self.before.insert(below, block);
        }
    }

    /// The place of one byte of the source.
    pub fn span(&self, start: usize) -> Span {
        let (line, column) = self.lines.position(start);
        Span { start: start as u32, end: start as u32 + 1, line, column, end_line: line, end_column: column + 1 }
    }

    /// The block above a line of code.
    pub fn before(&self, line: u32) -> Option<usize> {
        self.before.get(&line).copied()
    }

    /// The block of the comment that ends a line of code.
    pub fn trailing(&self, line: u32) -> Option<usize> {
        self.trailing.get(&line).copied()
    }

    pub fn doc(&self, block: usize) -> &Doc {
        let block = &self.blocks[block];
        block.doc.get_or_init(|| {
            let mut reader = Reader::new(&self.source);
            for id in block.comments.clone() {
                let comment = &self.comments[id];
                // A type can continue on the lines below its tag.
                if comment.span.start as usize >= reader.consumed {
                    if !comment.tag_range().is_empty() {
                        reader.note(comment.tag_range(), TokenType::Keyword);
                    }
                    reader.read_tag(comment.tag(&self.source), comment.pos, id, comment.span.line);
                }
            }
            reader.doc
        })
    }

    /// The types that the comments declare.
    pub fn declarations(&self) -> Vec<Declared> {
        self.declarations_in(0..self.comments.len())
    }

    /// The types that some of the comments declare.
    pub fn declarations_in(&self, comments: Range<usize>) -> Vec<Declared> {
        let declares = |comment: &Comment| {
            let tag = comment.tag(&self.source);
            if !matches!(tag, "class" | "alias" | "enum") {
                return None;
            }
            let mut reader = Reader::new(&self.source);
            let (NamePlace { name, .. }, _, rest) = reader.generic_name(comment.pos)?;
            let parents = if tag == "class" { reader.parents(rest) } else { Vec::new() };
            Some(Declared { name, parents })
        };
        self.comments[comments].iter().filter_map(declares).collect()
    }

    /// Each name of a type in the comments, where it is declared and where it is used, once.
    pub fn type_names(&self) -> Vec<NamePlace> {
        let mut out = BTreeMap::new();
        for doc in (0..self.blocks.len()).map(|block| self.doc(block)) {
            let classes = doc.classes.iter().map(|class| (class.start, &class.name));
            let aliases = doc.aliases.iter().map(|alias| (alias.start, &alias.name));
            let enums = doc.enumeration.iter().map(|read| (read.start, &read.name));
            out.extend(classes.chain(aliases).chain(enums));
        }
        for written in self.written().0 {
            written.each(&mut |node| {
                if let TypeKind::Name { name, .. } = &node.kind {
                    out.insert(node.start, name);
                }
            });
        }
        out.into_iter().map(|(start, name)| NamePlace { name: name.clone(), start }).collect()
    }

    /// Every type that the source writes, and the names of every type parameter that it
    /// declares.
    pub fn written(&self) -> (Vec<&Type>, BTreeSet<&str>) {
        let (mut types, mut params) = (Vec::new(), BTreeSet::new());
        for block in 0..self.blocks.len() {
            let doc = self.doc(block);
            types.extend(&doc.written);
            params.extend(doc.type_params.iter().map(|param| &*param.name));
        }
        for written in &types {
            written.each(&mut |node| match &node.kind {
                TypeKind::Mapped { name, .. } => {
                    params.insert(name);
                }
                TypeKind::Function(function) => params.extend(function.type_params.iter().map(|param| &*param.name)),
                _ => {}
            });
        }
        (types, params)
    }
}
