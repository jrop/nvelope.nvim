//! Reads LuaCATS types, such as `string[]|{ x: number }`, into trees.
use std::ops::Range;

/// What a word or a sign is, in the code or in an annotation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TokenType {
    Keyword,
    Operator,
    Number,
    String,
    Type,
    Variable,
    Parameter,
    Property,
    Function,
    Method,
}

/// A word or a sign of an annotation, by its bytes in the source.
#[derive(Clone, Debug)]
pub struct Word {
    pub range: Range<usize>,
    pub kind: TokenType,
}

/// The value of a literal type, or the key of a field.
#[derive(Clone, Debug, PartialEq)]
pub enum Literal {
    String(Vec<u8>),
    Number(f64),
    Boolean(bool),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Type {
    /// Where the type starts in its source.
    pub start: usize,
    /// The type as written, on one line.
    pub text: String,
    pub kind: TypeKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TypeKind {
    /// `args` holds, for example, `string` and `T` in `table<string, T>`.
    Name { name: String, args: Option<Vec<Type>> },
    /// A name in backticks: the class that a string argument names.
    Template(String),
    Literal(Literal),
    Array(Box<Type>),
    /// `T?`.
    Optional(Box<Type>),
    /// `T...`.
    Variadic(Box<Type>),
    Keyof(Box<Type>),
    Union(Vec<Type>),
    Intersection(Vec<Type>),
    /// `T[K]`, the type of the field `K` of `T`.
    Index { object: Box<Type>, key: Box<Type> },
    Tuple(Vec<Type>),
    Table(Vec<Field>),
    /// `{ [K in keyof T]: V }`.
    Mapped { name: String, keys: Box<Type>, value: Box<Type> },
    Function(Function),
    /// A text that is not a type, and why.
    Invalid(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum FieldKey {
    /// The name of the field, or its literal key.
    Literal(Literal),
    /// The type of an index field's keys, such as `string` in `[string]`.
    Type(Type),
}

impl From<Type> for FieldKey {
    fn from(key: Type) -> FieldKey {
        match key.kind {
            TypeKind::Literal(literal) => FieldKey::Literal(literal),
            _ => FieldKey::Type(key),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub key: FieldKey,
    pub optional: bool,
    pub value: Type,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TypeParam {
    pub name: String,
    /// Such as `table` in `T: table`.
    pub bound: Option<Type>,
    /// Whether it stands for several types, as `R...` does.
    pub variadic: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Param {
    pub name: String,
    pub optional: bool,
    pub value: Option<Type>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Return {
    pub name: Option<String>,
    pub value: Type,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Function {
    /// Whether it may suspend the coroutine that calls it.
    pub is_async: bool,
    pub type_params: Vec<TypeParam>,
    pub params: Vec<Param>,
    pub returns: Vec<Return>,
}

impl Type {
    /// The types right inside this one, in source order.
    pub fn children(&self) -> Vec<&Type> {
        match &self.kind {
            TypeKind::Name { args, .. } => args.iter().flatten().collect(),
            TypeKind::Template(_) | TypeKind::Literal(_) | TypeKind::Invalid(_) => Vec::new(),
            TypeKind::Array(inner)
            | TypeKind::Optional(inner)
            | TypeKind::Variadic(inner)
            | TypeKind::Keyof(inner) => vec![inner],
            TypeKind::Union(items) | TypeKind::Intersection(items) | TypeKind::Tuple(items) => {
                items.iter().collect()
            }
            TypeKind::Index { object, key } => vec![object, key],
            TypeKind::Table(fields) => fields.iter().flat_map(Field::children).collect(),
            TypeKind::Mapped { keys, value, .. } => vec![keys, value],
            TypeKind::Function(function) => {
                let bounds = function.type_params.iter().filter_map(|param| param.bound.as_ref());
                let params = function.params.iter().filter_map(|param| param.value.as_ref());
                bounds.chain(params).chain(function.returns.iter().map(|item| &item.value)).collect()
            }
        }
    }

    /// Calls `visit` with this type, then with each one inside it.
    pub fn each<'a>(&'a self, visit: &mut dyn FnMut(&'a Type)) {
        visit(self);
        for child in self.children() {
            child.each(visit);
        }
    }
}

impl Field {
    fn children(&self) -> impl Iterator<Item = &Type> {
        let key = if let FieldKey::Type(key) = &self.key { Some(key) } else { None };
        key.into_iter().chain([&self.value])
    }
}

// ----------------------------------------------------------------------------
// Scanning
// ----------------------------------------------------------------------------

pub(super) fn is_blank(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t')
}

pub(super) fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// Where the bytes from `pos` on stop to be `accepted`.
pub(super) fn skip(source: &[u8], pos: usize, accepted: impl Fn(u8) -> bool) -> usize {
    let rest = source.get(pos..).unwrap_or_default();
    pos + rest.iter().take_while(|byte| accepted(**byte)).count()
}

/// Where the word at `pos` stops: a letter or `_`, then bytes that are `accepted`.
pub(super) fn word(source: &[u8], pos: usize, accepted: impl Fn(u8) -> bool) -> Option<usize> {
    let first = *source.get(pos)?;
    (first.is_ascii_alphabetic() || first == b'_').then(|| skip(source, pos, accepted))
}

pub(super) fn text(source: &[u8], start: usize, end: usize) -> String {
    String::from_utf8_lossy(&source[start..end]).into_owned()
}

// ----------------------------------------------------------------------------
// Reading
// ----------------------------------------------------------------------------

/// Deeper brackets than any program writes, before the stack of the thread is full.
const MAX_DEPTH: usize = 200;

type Read<T> = Result<T, String>;

struct Reader<'a> {
    source: &'a [u8],
    pos: usize,
    /// How many brackets are open.
    depth: usize,
    /// Whether a comma separates the items of the innermost brackets.
    in_list: bool,
    /// The words so far.
    words: &'a mut Vec<Word>,
}

impl<'a> Reader<'a> {
    fn new(source: &'a [u8], pos: usize, words: &'a mut Vec<Word>) -> Reader<'a> {
        Reader { source, pos, depth: 0, in_list: false, words }
    }

    /// Notes what the text from `start` to here is.
    fn note(&mut self, start: usize, kind: TokenType) {
        self.words.push(Word { range: start..self.pos, kind });
    }

    fn at(&self, offset: usize) -> Option<u8> {
        self.source.get(self.pos + offset).copied()
    }

    fn starts_with(&self, text: &str) -> bool {
        self.source[self.pos.min(self.source.len())..].starts_with(text.as_bytes())
    }

    /// The next byte that is not a blank, or nothing at the end of the type's line. Inside
    /// brackets, a type goes on in the next comment line.
    fn peek(&mut self) -> Option<u8> {
        self.pos = skip(self.source, self.pos, is_blank);
        while self.depth > 0 {
            let line = self.pos + usize::from(self.at(0) == Some(b'\r'));
            if self.source.get(line) != Some(&b'\n') {
                break;
            }
            let dashes = skip(self.source, line + 1, is_blank);
            if !self.source[dashes..].starts_with(b"---") {
                break;
            }
            self.pos = skip(self.source, dashes + 3, is_blank);
        }
        self.at(0).filter(|byte| !matches!(byte, b'\r' | b'\n'))
    }

    /// Moves to `end`, and returns the text before it.
    fn take_to(&mut self, end: usize) -> String {
        let taken = text(self.source, self.pos, end);
        self.pos = end;
        taken
    }

    fn take(&mut self, text: &str) -> bool {
        let found = self.starts_with(text);
        if found {
            self.pos += text.len();
        }
        found
    }

    fn take_name(&mut self, kind: TokenType) -> Option<String> {
        let start = self.pos;
        let name = self.take_to(word(self.source, start, is_word)?);
        self.note(start, kind);
        Some(name)
    }

    /// Takes a sign, such as `?`.
    fn take_operator(&mut self, text: &str) -> bool {
        let start = self.pos;
        let found = self.take(text);
        if found {
            self.note(start, TokenType::Operator);
        }
        found
    }

    fn accept(&mut self, byte: u8) -> bool {
        if self.peek() != Some(byte) {
            return false;
        }
        self.pos += 1;
        match byte {
            b'(' | b'[' | b'{' | b'<' => self.depth += 1,
            b')' | b']' | b'}' | b'>' => self.depth = self.depth.saturating_sub(1),
            _ => {}
        }
        true
    }

    fn expect(&mut self, byte: u8) -> Read<()> {
        self.expect_or(byte, || format!("expected '{}'", byte as char))
    }

    fn expect_or(&mut self, byte: u8, message: impl FnOnce() -> String) -> Read<()> {
        if self.accept(byte) { Ok(()) } else { Err(message()) }
    }

    /// What `read` returns, for brackets whose commas separate items or not.
    fn within<T>(&mut self, in_list: bool, read: impl FnOnce(&mut Self) -> Read<T>) -> Read<T> {
        let outer = std::mem::replace(&mut self.in_list, in_list);
        let result = read(self);
        self.in_list = outer;
        result
    }

    /// The items up to `close`, separated by commas.
    fn list<T>(&mut self, close: u8, item: fn(&mut Self) -> Read<T>) -> Read<Vec<T>> {
        let mut items = Vec::new();
        while !self.accept(close) {
            items.push(self.within(true, item)?);
            if !self.accept(b',') && self.peek() != Some(close) {
                return Err(format!("expected ',' or '{}'", close as char));
            }
        }
        Ok(items)
    }

    fn node(&self, start: usize, kind: TypeKind) -> Type {
        let written = text(self.source, start, self.pos);
        let mut lines = written.split('\n');
        let mut text = lines.next().unwrap_or_default().to_string();
        for line in lines {
            text.truncate(text.trim_end().len());
            let line = line.trim_start_matches([' ', '\t']).trim_start_matches('-');
            text.push(' ');
            text.push_str(line.trim_start_matches([' ', '\t']));
        }
        Type { start, text, kind }
    }

    /// Such as `my.Class` or `ffi.cdata*`.
    fn dotted_name(&mut self) -> Option<String> {
        let mut end = word(self.source, self.pos, is_word)?;
        while self.source.get(end) == Some(&b'.') {
            let Some(next) = word(self.source, end + 1, is_word) else { break };
            end = next;
        }
        Some(self.take_to(end + usize::from(self.source.get(end) == Some(&b'*'))))
    }

    fn bound(&mut self) -> Read<Option<Type>> {
        if self.accept(b':') { self.union().map(Some) } else { Ok(None) }
    }

    fn type_param(&mut self) -> Read<TypeParam> {
        self.peek();
        let name = self.take_name(TokenType::Type).ok_or("expected a type parameter")?;
        let variadic = self.take_operator("...");
        Ok(TypeParam { name, variadic, bound: self.bound()? })
    }

    fn param(&mut self) -> Read<Param> {
        self.peek();
        let name = if self.take("...") { Some("...".to_string()) } else { self.take_name(TokenType::Parameter) };
        let name = name.ok_or("expected a parameter name")?;
        let optional = self.take_operator("?");
        Ok(Param { name, optional, value: self.bound()? })
    }

    fn named_return(&mut self) -> Read<Return> {
        self.peek();
        let mut name = None;
        if self.take("...") {
            name = Some("...".to_string());
            let colon = skip(self.source, self.pos, is_blank);
            self.pos = colon + usize::from(self.source.get(colon) == Some(&b':'));
        } else if let Some(end) = word(self.source, self.pos, is_word) {
            // In `fun(): string? : Iterator over x`, the text after ` : ` is a description.
            let colon = end + usize::from(self.source.get(end) == Some(&b'?'));
            if self.source.get(colon) == Some(&b':') {
                name = self.take_name(TokenType::Variable);
                self.pos = colon + 1;
            }
        }
        Ok(Return { name, value: self.union()? })
    }

    /// In a list, a comma after the return type separates the items of the list, so several
    /// returns need parentheses there.
    fn returns(&mut self) -> Read<Vec<Return>> {
        let (start, known) = (self.pos, self.words.len());
        if self.accept(b'(') {
            let returns = self.list(b')', Self::named_return)?;
            if returns.len() != 1 || returns[0].name.is_some() {
                return Ok(returns);
            }
            self.pos = start;
            self.words.truncate(known);
        }
        let mut returns = vec![self.named_return()?];
        while !self.in_list && self.accept(b',') {
            returns.push(self.named_return()?);
        }
        Ok(returns)
    }

    fn function(&mut self, start: usize, is_async: bool) -> Read<Type> {
        let type_params = if self.accept(b'<') { self.list(b'>', Self::type_param)? } else { Vec::new() };
        self.expect(b'(')?;
        let params = self.list(b')', Self::param)?;
        let returns = if self.accept(b':') { self.returns()? } else { Vec::new() };
        let function = Function { is_async, type_params, params, returns };
        Ok(self.node(start, TypeKind::Function(function)))
    }

    fn field(&mut self) -> Read<Field> {
        let key = if self.accept(b'[') {
            let key = self.union()?;
            self.expect_or(b']', || "expected ']' after an index type".to_string())?;
            key.into()
        } else {
            let name = self.take_name(TokenType::Property).ok_or("expected a field name")?;
            FieldKey::Literal(Literal::String(name.into_bytes()))
        };
        let optional = self.take_operator("?");
        self.expect_or(b':', || "expected ':' after a field name".to_string())?;
        Ok(Field { key, optional, value: self.union()? })
    }

    /// Where `K` stops and where `in` stops in `[K in keyof T]`.
    fn mapped_name(&self) -> Option<(usize, usize, usize)> {
        let start = skip(self.source, self.pos + 1, is_blank);
        let end = word(self.source, start, is_word)?;
        let operator = skip(self.source, end, is_blank);
        let is_in = operator > end && self.source[operator..].starts_with(b"in");
        let after = operator + 2;
        (is_in && self.source.get(after).copied().is_some_and(is_blank)).then_some((start, end, after))
    }

    fn table(&mut self, start: usize) -> Read<Type> {
        self.expect(b'{')?;
        if self.peek() == Some(b'[')
            && let Some((name_start, name_end, after)) = self.mapped_name()
        {
            let name = text(self.source, name_start, name_end);
            self.accept(b'[');
            self.words.push(Word { range: name_start..name_end, kind: TokenType::Type });
            self.words.push(Word { range: after - "in".len()..after, kind: TokenType::Keyword });
            self.pos = after;
            let keys = Box::new(self.union()?);
            self.expect(b']')?;
            self.expect(b':')?;
            let value = Box::new(self.union()?);
            self.expect(b'}')?;
            return Ok(self.node(start, TypeKind::Mapped { name, keys, value }));
        }
        let mut fields = Vec::new();
        while !self.accept(b'}') {
            if self.peek().is_none() {
                return Err("expected '}'".to_string());
            }
            fields.push(self.within(true, Self::field)?);
            if !self.accept(b',') {
                self.accept(b';');
            }
        }
        Ok(self.node(start, TypeKind::Table(fields)))
    }

    fn quoted(&mut self, quote: u8) -> Read<TypeKind> {
        let end = skip(self.source, self.pos + 1, |byte| byte != quote && !matches!(byte, b'\r' | b'\n'));
        if self.source.get(end) != Some(&quote) {
            return Err(format!("expected {} to close a string", quote as char));
        }
        let value = self.source[self.pos + 1..end].to_vec();
        self.pos = end + 1;
        Ok(TypeKind::Literal(Literal::String(value)))
    }

    fn template(&mut self) -> Option<TypeKind> {
        let end = skip(self.source, self.pos + 1, is_word);
        let is_template = self.at(0) == Some(b'`') && end > self.pos + 1 && self.source.get(end) == Some(&b'`');
        let name = is_template.then(|| text(self.source, self.pos + 1, end))?;
        self.pos = end + 1;
        Some(TypeKind::Template(name))
    }

    fn number(&mut self) -> Option<TypeKind> {
        let digits = self.pos + usize::from(self.at(0) == Some(b'-'));
        let is_digit = |byte: u8| byte.is_ascii_digit();
        let mut end = skip(self.source, digits, is_digit);
        if end == digits {
            return None;
        }
        if self.source.get(end) == Some(&b'.') {
            end = skip(self.source, end + 1, is_digit);
        }
        self.take_to(end).parse().ok().map(|value| TypeKind::Literal(Literal::Number(value)))
    }

    /// Moves past `fun` or `async fun` before a `(` or a `<`, and says whether it is async.
    fn take_fun(&mut self) -> Option<bool> {
        let blanks = self.pos + 5;
        let after = skip(self.source, blanks, is_blank);
        let is_async = self.starts_with("async") && after > blanks;
        let fun = if is_async { after } else { self.pos };
        let is_fun = self.source[fun..].starts_with(b"fun")
            && matches!(self.source.get(fun + 3), Some(b'(' | b'<'));
        is_fun.then(|| {
            if is_async {
                self.words.push(Word { range: self.pos..self.pos + "async".len(), kind: TokenType::Keyword });
            }
            self.pos = fun + 3;
            self.note(fun, TokenType::Keyword);
            is_async
        })
    }

    fn primary(&mut self) -> Read<Type> {
        let first = self.peek();
        let start = self.pos;
        if self.depth > MAX_DEPTH {
            return Err("too many open brackets".to_string());
        }
        if self.accept(b'(') {
            let inner = self.within(false, Self::union)?;
            self.expect(b')')?;
            return Ok(self.node(start, inner.kind));
        }
        if first == Some(b'{') {
            return self.table(start);
        }
        if self.accept(b'[') {
            let items = self.list(b']', Self::union)?;
            return Ok(self.node(start, TypeKind::Tuple(items)));
        }
        if let Some(quote @ (b'"' | b'\'')) = first {
            let literal = self.quoted(quote)?;
            self.note(start, TokenType::String);
            return Ok(self.node(start, literal));
        }
        if let Some(kind) = self.template().or_else(|| self.number()) {
            let is_number = matches!(kind, TypeKind::Literal(_));
            self.note(start, if is_number { TokenType::Number } else { TokenType::Type });
            return Ok(self.node(start, kind));
        }
        if let Some(is_async) = self.take_fun() {
            return self.function(start, is_async);
        }
        if self.starts_with("keyof") && self.at(5).is_some_and(is_blank) {
            self.pos += "keyof".len();
            self.note(start, TokenType::Keyword);
            self.pos = skip(self.source, self.pos, is_blank);
            let inner = Box::new(self.postfix()?);
            return Ok(self.node(start, TypeKind::Keyof(inner)));
        }
        let name = self.dotted_name().ok_or("expected a type")?;
        self.note(start, TokenType::Type);
        if name == "true" || name == "false" {
            return Ok(self.node(start, TypeKind::Literal(Literal::Boolean(name == "true"))));
        }
        let has_args = self.at(0) == Some(b'<') && self.accept(b'<');
        let args = if has_args { Some(self.list(b'>', Self::union)?) } else { None };
        Ok(self.node(start, TypeKind::Name { name, args }))
    }

    /// A type and what is written right after it, such as `[]` or `?`.
    fn postfix(&mut self) -> Read<Type> {
        self.peek();
        let start = self.pos;
        let mut read = self.primary()?;
        loop {
            let kind = if self.take("[]") {
                TypeKind::Array(Box::new(read))
            } else if self.take_operator("?") {
                TypeKind::Optional(Box::new(read))
            } else if self.take_operator("...") {
                TypeKind::Variadic(Box::new(read))
            } else if self.at(0) == Some(b'[') {
                self.accept(b'[');
                let key = Box::new(self.union()?);
                self.expect(b']')?;
                TypeKind::Index { object: Box::new(read), key }
            } else {
                return Ok(read);
            };
            read = self.node(start, kind);
        }
    }

    fn members(
        &mut self,
        operator: u8,
        kind: fn(Vec<Type>) -> TypeKind,
        member: fn(&mut Self) -> Read<Type>,
    ) -> Read<Type> {
        self.peek();
        let start = self.pos;
        let first = member(self)?;
        let mut members = vec![first];
        let mut stop = self.pos;
        while self.accept(operator) {
            self.note(self.pos - 1, TokenType::Operator);
            if self.peek().is_none() {
                return Err(format!("expected a type after '{}'", operator as char));
            }
            members.push(member(self)?);
            stop = self.pos;
        }
        self.pos = stop;
        if members.len() == 1 {
            return Ok(members.remove(0));
        }
        Ok(self.node(start, kind(members)))
    }

    fn intersection(&mut self) -> Read<Type> {
        self.members(b'&', TypeKind::Intersection, Self::postfix)
    }

    fn union(&mut self) -> Read<Type> {
        self.members(b'|', TypeKind::Union, Self::intersection)
    }
}

/// The type at `pos`, which a description may follow, or an `Invalid` one that says why there
/// is none. Also returns where it stops, and adds its words to `words`.
pub fn parse(source: &[u8], pos: usize, words: &mut Vec<Word>) -> (Type, usize) {
    let mut reader = Reader::new(source, pos, words);
    let reason = match reader.union() {
        Ok(read) => return (read, reader.pos),
        Err(reason) => reason,
    };
    let end = skip(source, pos, |byte| !matches!(byte, b'\r' | b'\n'));
    let line = text(source, pos, end);
    let message = format!("cannot read type '{}': {reason}", line.trim());
    (Type { start: pos, text: line, kind: TypeKind::Invalid(message) }, end)
}

/// The type that a string of the code writes, or why it writes none.
pub fn parse_whole(text: &[u8]) -> Result<Type, String> {
    let (read, end) = parse(text, 0, &mut Vec::new());
    if let TypeKind::Invalid(message) = read.kind {
        return Err(message);
    }
    if skip(text, end, is_blank) < text.len() {
        let text = String::from_utf8_lossy(text);
        return Err(format!("cannot read type '{text}': expected nothing after '{}'", read.text));
    }
    Ok(read)
}

/// The type parameters at `pos`, such as `T: table, U`, and where they stop. Adds their words
/// to `words`.
pub fn type_params(source: &[u8], pos: usize, words: &mut Vec<Word>) -> (Vec<TypeParam>, usize) {
    let (mut reader, mut params) = (Reader::new(source, pos, words), Vec::new());
    while let Ok(param) = reader.type_param() {
        params.push(param);
        if !reader.accept(b',') {
            break;
        }
    }
    (params, reader.pos)
}
