use nvelope::types::syntax::*;

fn shown<T>(items: &[T], show: impl Fn(&T) -> String) -> String {
    items.iter().map(show).collect::<Vec<_>>().join(", ")
}

fn literal(value: &Literal) -> String {
    match value {
        Literal::String(text) => format!("{:?}", String::from_utf8_lossy(text)),
        Literal::Number(number) => number.to_string(),
        Literal::Boolean(value) => value.to_string(),
    }
}

fn mark(optional: bool) -> &'static str {
    if optional { "?" } else { "" }
}

fn field(field: &Field) -> String {
    let key = match &field.key {
        FieldKey::Literal(key) => literal(key),
        FieldKey::Type(key) => format!("[{}]", show(key)),
    };
    format!("{key}{}: {}", mark(field.optional), show(&field.value))
}

/// The structure of a type, with each kind by name, and without positions and texts.
fn show(node: &Type) -> String {
    match &node.kind {
        TypeKind::Name { name, args: None } => name.clone(),
        TypeKind::Name { name, args: Some(args) } => format!("{name}<{}>", shown(args, show)),
        TypeKind::Template(name) => format!("template({name})"),
        TypeKind::Literal(value) => format!("literal({})", literal(value)),
        TypeKind::Array(inner) => format!("array({})", show(inner)),
        TypeKind::Optional(inner) => format!("optional({})", show(inner)),
        TypeKind::Variadic(inner) => format!("variadic({})", show(inner)),
        TypeKind::Keyof(inner) => format!("keyof({})", show(inner)),
        TypeKind::Union(members) => format!("union({})", shown(members, show)),
        TypeKind::Intersection(members) => format!("intersection({})", shown(members, show)),
        TypeKind::Index { object, key } => format!("index({}, {})", show(object), show(key)),
        TypeKind::Tuple(items) => format!("tuple({})", shown(items, show)),
        TypeKind::Table(fields) => format!("table({})", shown(fields, field)),
        TypeKind::Mapped { name, keys, value } => format!("mapped({name} in {}: {})", show(keys), show(value)),
        TypeKind::Function(function) => {
            let bound = |bound: &Option<Type>| bound.as_ref().map_or(String::new(), |bound| format!(": {}", show(bound)));
            let type_params = shown(&function.type_params, |param| format!("{}{}", param.name, bound(&param.bound)));
            let params =
                shown(&function.params, |param| format!("{}{}{}", param.name, mark(param.optional), bound(&param.value)));
            let returns = shown(&function.returns, |item| {
                let name = item.name.as_ref().map_or(String::new(), |name| format!("{name}: "));
                format!("{name}{}", show(&item.value))
            });
            let is_async = if function.is_async { "async " } else { "" };
            format!("{is_async}function<{type_params}>({params}) -> ({returns})")
        }
        TypeKind::Invalid(message) => format!("invalid({message})"),
    }
}

fn read(text: &str) -> Type {
    parse(text.as_bytes(), 0, &mut Vec::new()).0
}

#[track_caller]
fn reads(text: &str, wanted: &str) {
    assert_eq!(show(&read(text)), wanted);
}

#[track_caller]
fn rejects(text: &str, message: &str) {
    assert_eq!(read(text).kind, TypeKind::Invalid(message.to_string()));
}

#[test]
fn reads_names_with_their_arguments() {
    reads("my.Class", "my.Class");
    reads("ffi.cdata*", "ffi.cdata*");
    reads("table<string, my.Box<T>>", "table<string, my.Box<T>>");
}

#[test]
fn reads_literals() {
    reads("'n'", r#"literal("n")"#);
    reads("\"it's\"", r#"literal("it's")"#);
    reads("-1.5", "literal(-1.5)");
    reads("false", "literal(false)");
}

#[test]
fn stops_after_the_type_where_a_description_starts() {
    let text = "string[] the names, in order";
    let (read, end) = parse(text.as_bytes(), 0, &mut Vec::new());
    assert_eq!(read.text, "string[]");
    assert_eq!(&text[end..], " the names, in order");
}

#[test]
fn gives_each_node_its_text_and_where_it_starts_in_the_source() {
    let (read, _) = parse(b"--- @type string|my.Class", 10, &mut Vec::new());
    assert_eq!(read.start, 10);
    let TypeKind::Union(members) = &read.kind else { panic!("{read:?}") };
    assert_eq!((members[1].start, &*members[1].text), (17, "my.Class"));
}

#[test]
fn binds_postfixes_tightest_then_intersections_then_unions() {
    reads("A | B & C[]?", "union(A, intersection(B, optional(array(C))))");
    reads("(A|B)[]", "array(union(A, B))");
}

#[test]
fn reads_table_types_and_tuples() {
    reads(
        "{ x: A, y?: B; ['a b']: C, [string]: D }",
        r#"table("x": A, "y"?: B, "a b": C, [string]: D)"#,
    );
    reads("[A, B...]", "tuple(A, variadic(B))");
}

#[test]
fn reads_a_type_that_continues_on_the_next_comment_line_inside_brackets() {
    let text = "{\n---   x: A,\n---   y: B,\n--- }\n--- more";
    let (read, end) = parse(text.as_bytes(), 0, &mut Vec::new());
    assert_eq!(show(&read), r#"table("x": A, "y": B)"#);
    assert_eq!(read.text, "{ x: A, y: B, }");
    assert_eq!(&text[end..], "\n--- more");
}

#[test]
fn reads_function_types() {
    reads(
        "fun(a: A, b?: B, c, ...: D): E|nil, F",
        "function<>(a: A, b?: B, c, ...: D) -> (union(E, nil), F)",
    );
    reads(
        "async fun<T: table>(): (ok: boolean, value: T)",
        "async function<T: table>() -> (ok: boolean, value: T)",
    );
}

#[test]
fn ends_the_returns_of_a_function_inside_brackets_at_a_comma() {
    let read = read("{ get: fun(): A, size: B }");
    let TypeKind::Table(fields) = &read.kind else { panic!("{read:?}") };
    assert_eq!(fields.len(), 2);
    assert_eq!(fields[0].value.text, "fun(): A");
}

#[test]
fn reads_several_returns_of_a_function_that_parentheses_group() {
    reads("table<string, (fun(): A, B)>", "table<string, function<>() -> (A, B)>");
}

#[test]
fn reads_the_operators_of_generic_types() {
    reads("`T`", "template(T)");
    reads("T[K]", "index(T, K)");
    reads("keyof T", "keyof(T)");
    reads("{ [K in keyof T]: T[K]? }", "mapped(K in keyof(T): optional(index(T, K)))");
}

#[test]
fn says_why_it_cannot_read_a_type() {
    rejects("string|", "cannot read type 'string|': expected a type after '|'");
    rejects("{ x: A", "cannot read type '{ x: A': expected '}'");
    rejects("table<A B>", "cannot read type 'table<A B>': expected ',' or '>'");
    rejects("'open", "cannot read type ''open': expected ' to close a string");
    rejects("", "cannot read type '': expected a type");
}

/// A thread of the program has less stack than one of Lua has levels.
#[test]
fn refuses_brackets_that_would_fill_the_stack() {
    let TypeKind::Invalid(message) = read(&"(".repeat(100_000)).kind else { panic!("it was read") };
    assert!(message.ends_with("too many open brackets"));
}
