//! Random sources. LuaJIT itself decides which of them are valid, and this parser
//! must agree.
use super::coverage::check_coverage;
use super::lower::{lua51, try_compile};
use nvelope::parser::{parse, parse_syntax, scope};
use std::path::Path;

const MUTANTS: usize = 100_000;

/// Lowering a source takes much longer than parsing it.
const LOWERED: usize = 4_000;

const FRAGMENTS: &[&str] = &[
    " ", "\n", "\r\n", "(", ")", "{", "}", "[", "]", "[[", "]]", "[==[", "--", "--[[", "\"", "'",
    "\\", ",", ";", ":", "::", ".", "..", "...", "=", "==", "~=", "!=", "+=", "?", "?.", "??", "->",
    "|", "||", "&&", "!", "#", "0x", "1e", "1_0", "0b1", "end", "local", "function", "return", "if",
    "then", "do", "goto", "continue", "const", "x", "nil", "break ", "goto x ", "::x::", "const x = 1 ",
    "local x ", "x = 2 ", "repeat ", "until x ", "while x do ", " end ", "function f(...) ",
];

/// A small generator, so that a failure repeats.
pub struct Random(u64);

impl Random {
    /// `FUZZ_SEED` picks another series.
    pub fn seeded() -> Random {
        let seed = std::env::var("FUZZ_SEED").ok().and_then(|seed| seed.parse().ok()).unwrap_or(1);
        Random(0x9E37_79B9 * seed)
    }

    /// A number from 0 up to `limit`.
    pub fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit as u64) as usize
    }
}

fn lua_files(dir: &Path, out: &mut Vec<Vec<u8>>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut paths: Vec<_> = entries.map(|entry| entry.unwrap().path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            lua_files(&path, out);
        } else if path.extension().is_some_and(|extension| extension == "lua") {
            out.push(std::fs::read(path).unwrap());
        }
    }
}

fn mutate(source: &mut Vec<u8>, random: &mut Random) {
    let at = random.below(source.len() + 1);
    if random.below(3) == 0 {
        let end = (at + random.below(9)).min(source.len());
        source.drain(at..end);
        return;
    }
    let fragment = FRAGMENTS[random.below(FRAGMENTS.len())];
    source.splice(at..at, fragment.bytes());
}

fn luajit_error(lua: &mlua::Lua, source: &[u8]) -> Option<String> {
    lua.load(source).set_name("@x").into_function().err().map(|error| error.to_string())
}

/// The registers that LuaJIT needs are its own business, so a parser cannot tell.
fn is_about_registers(message: &str) -> bool {
    message.contains("function or expression too complex")
}

/// LuaJIT looks for the `=` of `+=` one byte ahead, so it also takes the `==` of
/// `+==`. Nobody means to write that, and this parser refuses it.
fn is_doubled_equal(text: &str) -> bool {
    ["+==", "-==", "*==", "/==", "%==", "..==", "&==", "|==", "<<==", ">>=="]
        .iter()
        .any(|operator| text.contains(operator))
}

fn check(lua: &mlua::Lua, source: &[u8]) -> bool {
    let text = String::from_utf8_lossy(source);
    let ours = parse(source).errors.into_iter().next();
    let theirs = luajit_error(lua, source).filter(|message| !is_about_registers(message));
    match (&ours, &theirs) {
        (Some(_), None) if is_doubled_equal(&text) => false,
        (Some(ours), None) => panic!("only the parser refuses ({ours:?}):\n{text}"),
        (None, Some(theirs)) => panic!("only LuaJIT refuses ({theirs}):\n{text}"),
        _ => ours.is_none(),
    }
}

/// The sources that Neovim comes with.
pub fn lua_sources() -> Vec<Vec<u8>> {
    let runtime = nvelope::nvim::variable("VIMRUNTIME").expect("nvim is on PATH");
    let mut sources = Vec::new();
    lua_files(&Path::new(&runtime).join("lua"), &mut sources);
    sources
}

/// Some lines of a source, with a few changes.
fn mutant(sources: &[Vec<u8>], random: &mut Random) -> Vec<u8> {
    let source = &sources[random.below(sources.len())];
    let lines: Vec<&[u8]> = source.split_inclusive(|byte| *byte == b'\n').collect();
    let from = random.below(lines.len());
    let to = (from + 1 + random.below(14)).min(lines.len());
    let mut mutant = lines[from..to].concat();
    for _ in 0..random.below(3) {
        mutate(&mut mutant, random);
    }
    mutant
}

#[test]
fn agrees_with_luajit_on_which_mutants_are_valid() {
    let (sources, lua, mut random) = (lua_sources(), mlua::Lua::new(), Random::seeded());
    let valid = (0..MUTANTS).filter(|_| check(&lua, &mutant(&sources, &mut random))).count();
    assert!(valid > MUTANTS / 10, "only {valid} mutants are valid, so this proves little");
}

#[test]
fn parses_and_analyzes_every_mutant_without_raising_and_holds_every_token_of_an_error_free_one() {
    let (sources, mut random) = (lua_sources(), Random::seeded());
    for _ in 0..MUTANTS / 4 {
        let tree = parse_syntax(&mutant(&sources, &mut random));
        scope(&tree, None);
        if tree.errors.is_empty() {
            check_coverage(&tree);
        }
    }
}

const REFUSALS: &[&str] =
    &["continue outside a loop", "Lua 5.1 has no", "continue in a repeat loop whose until condition reads"];

const LOAD_EACH: &str = "
local chunks = {}
for chunk in (io.read '*a' .. '\\0'):gmatch '(.-)%z' do chunks[#chunks + 1] = chunk end
for index, chunk in ipairs(chunks) do
  local loaded, message = loadstring(chunk)
  if not loaded then io.write(index, '\\t', (message:gsub('\\n', ' ')), '\\n') end
end";

#[test]
fn compiles_every_error_free_mutant_to_code_that_has_nothing_left_to_lower_and_that_lua_51_loads() {
    let (sources, mut random) = (lua_sources(), Random::seeded());
    let mut outputs = Vec::new();
    for _ in 0..LOWERED {
        let mutant = mutant(&sources, &mut random);
        let Ok(source) = std::str::from_utf8(&mutant) else { continue };
        if !parse(source.as_bytes()).errors.is_empty() {
            continue;
        }
        match try_compile(source) {
            Ok(compiled) => outputs.push(compiled),
            Err(message) => assert!(
                REFUSALS.iter().any(|refusal| message.contains(refusal)),
                "lowering fails ({message}) on:\n{source}"
            ),
        }
    }
    assert!(outputs.len() > LOWERED / 20, "only {} mutants are valid", outputs.len());
    let failures = lua51(LOAD_EACH, outputs.join("\0").as_bytes()).unwrap_or_default();
    if let Some((index, message)) = failures.lines().find_map(|line| line.split_once('\t')) {
        let output = &outputs[index.parse::<usize>().unwrap() - 1];
        panic!("Lua 5.1 rejects the output ({message}):\n{output}");
    }
}

#[test]
fn holds_every_token_and_comment_of_neovims_own_sources_once() {
    for source in lua_sources() {
        let tree = parse(&source);
        assert_eq!(tree.errors, []);
        check_coverage(&tree);
    }
}

#[test]
fn says_what_luajit_says() {
    let locals = |count: usize| (0..count).map(|i| format!("local a{i} = {i}\n")).collect::<String>();
    let reads = |count: usize| (0..count).map(|i| format!("a{i}, ")).collect::<String>();
    let nested = |count: usize| format!("return {}1{}", "(".repeat(count), ")".repeat(count));
    let upvalues = |count| format!("{}\nlocal f = function()\n return {}1 end", locals(count), reads(count));
    let sources = [
        "break".to_string(),
        "while true do local f = function() break end end".into(),
        "if x then continue end".into(),
        "for i = 1, 2 do if x then break end end while x do continue end".into(),
        "goto x".into(),
        "do ::x:: end goto x".into(),
        "::x:: do goto x end".into(),
        "::a:: ::a::".into(),
        "::a:: do ::a:: end".into(),
        "goto x local a ::x:: print(a)".into(),
        "goto x local a ::x::".into(),
        "goto x local a ::x:: ; ::y:: ;".into(),
        "do goto x end local a, b ::x:: f()".into(),
        "repeat goto x local a ::x:: until a".into(),
        "repeat if x then continue end local a = 1 until a".into(),
        "repeat local a = 1 if x then continue end until a".into(),
        "function f() return ... end".into(),
        "local f = x -> ...".into(),
        "local f = |...| -> ...".into(),
        "const a = 1 a = 2".into(),
        "const a = 1 a += 2".into(),
        "const a = 1 function a() end".into(),
        "const a = 1 function a.b() end a.b = 1".into(),
        "const a = 1 local a = 2".into(),
        "const a = 1 local f = function(a) end".into(),
        "const a, a = 1".into(),
        "const self = 1 function f:m() end".into(),
        "local a = 1 const a = a".into(),
        "do const a = 1 end a = 2".into(),
        locals(200),
        locals(201),
        format!("{}for i = 1, 2 do end", locals(196)),
        format!("{}for i = 1, 2 do end", locals(197)),
        format!("function f()\n{}end", locals(201)),
        upvalues(60),
        upvalues(61),
        nested(197),
        nested(198),
        nested(199),
        nested(300),
        "do ".repeat(198) + &"end ".repeat(198),
        "do ".repeat(199) + &"end ".repeat(199),
        "local a = 1".to_string() + &" .. 1".repeat(196),
        "local a = 1".to_string() + &" .. 1".repeat(199),
        "local a = 1".to_string() + &" + 1".repeat(20_000),
    ];
    let lua = mlua::Lua::new();
    for source in &sources {
        let start: String = source.chars().take(80).collect();
        let ours = parse(source.as_bytes()).errors.into_iter().next();
        let theirs = luajit_error(&lua, source.as_bytes()).filter(|error| !is_about_registers(error));
        let ours = ours.map(|error| String::from_utf8(error.message).unwrap());
        // `syntax error: [string "x"]:1: no loop to break`
        let theirs = theirs.map(|error| error.splitn(4, ':').last().unwrap().trim().to_string());
        assert_eq!(ours, theirs, "{start}");
    }
}
