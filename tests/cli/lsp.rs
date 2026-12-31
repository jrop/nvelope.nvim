//! `nvl lsp`, with a client that speaks the protocol to it. A `|` in a text is the cursor.
use super::*;
use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader};
use std::process::{Child, ChildStdin};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(15);
const INIT: &str = "lua/demo/init.lua";

struct Client {
    project: Project,
    server: Child,
    stdin: ChildStdin,
    messages: Receiver<Json>,
    requests: u32,
    /// What the server says that it can do.
    capabilities: Json,
    /// The text of each open file, by its path in the project.
    texts: HashMap<String, String>,
    /// The latest diagnostics of each file, by its URI.
    diagnostics: HashMap<String, Vec<Json>>,
}

fn read_message(stdout: &mut impl BufRead) -> Option<Json> {
    let mut length = 0;
    loop {
        let mut line = String::new();
        stdout.read_line(&mut line).ok().filter(|count| *count > 0)?;
        if let Some(value) = line.strip_prefix("Content-Length: ") {
            length = value.trim().parse().unwrap();
        }
        if line.trim().is_empty() {
            break;
        }
    }
    let mut body = vec![0; length];
    stdout.read_exact(&mut body).ok()?;
    Some(serde_json::from_slice(&body).unwrap())
}

/// The text without its cursor, and the position of the cursor.
fn cursor(marked: &str) -> (String, Json) {
    let (before, after) = marked.split_once('|').expect(marked);
    let line = before.rsplit('\n').next().unwrap();
    let position =
        json!({ "line": before.matches('\n').count(), "character": line.encode_utf16().count() });
    (format!("{before}{after}"), position)
}

/// The byte of a line that is `character` UTF-16 units from its start.
fn byte_at(line: &str, character: &Json) -> usize {
    let mut units = character.as_u64().unwrap() as usize;
    for (i, c) in line.char_indices() {
        if units == 0 {
            return i;
        }
        units -= c.len_utf16();
    }
    line.len()
}

/// The text after the edits of an answer, which do not overlap.
fn edited(text: &str, edits: &Json) -> String {
    let offset = |place: &Json| {
        let row = place["line"].as_u64().unwrap() as usize;
        let before: usize = text.split_inclusive('\n').take(row).map(str::len).sum();
        before + byte_at(text[before..].split('\n').next().unwrap(), &place["character"])
    };
    let mut edits: Vec<_> = edits
        .as_array()
        .unwrap()
        .iter()
        .map(|edit| {
            let range = offset(&edit["range"]["start"])..offset(&edit["range"]["end"]);
            (range, edit["newText"].as_str().unwrap())
        })
        .collect();
    edits.sort_by_key(|(range, _)| range.start);
    let mut out = text.to_string();
    for (range, new) in edits.into_iter().rev() {
        out.replace_range(range, new);
    }
    out
}

impl Client {
    /// Opens the file `INIT` of a project that runs in Neovim.
    fn open(files: &[(&str, &str)]) -> Client {
        Client::open_project(Project::neovim(files))
    }

    fn open_project(project: Project) -> Client {
        let mut command = nvl_command(&["lsp"]);
        command.env("XDG_CACHE_HOME", project.beside("cache"));
        project.set_user(&mut command);
        let mut server = command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let (sender, messages) = channel();
        let mut stdout = BufReader::new(server.stdout.take().unwrap());
        std::thread::spawn(move || {
            while let Some(message) = read_message(&mut stdout) {
                if sender.send(message).is_err() {
                    return;
                }
            }
        });
        let stdin = server.stdin.take().unwrap();
        let (texts, diagnostics) = (HashMap::new(), HashMap::new());
        let mut client = Client { project, server, stdin, messages, requests: 0, capabilities: Json::Null, texts, diagnostics };
        let root = client.uri("");
        let params = json!({ "rootUri": root.trim_end_matches('/'), "capabilities": {} });
        client.capabilities = client.request("initialize", params)["capabilities"].clone();
        client.notify("initialized", json!({}));
        client.open_file(INIT);
        client
    }

    fn uri(&self, path: &str) -> String {
        let root = self.project.root();
        format!("file://{}{root}/{path}", if root.starts_with('/') { "" } else { "/" })
    }

    fn send(&mut self, message: Json) {
        let body = message.to_string();
        write!(self.stdin, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        self.stdin.flush().unwrap();
    }

    fn notify(&mut self, method: &str, params: Json) {
        self.send(json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    /// Takes the next message, and keeps the diagnostics that it has.
    #[track_caller]
    fn receive(&mut self, deadline: Instant, waits_for: &str) -> Json {
        let left = deadline.saturating_duration_since(Instant::now());
        let message = self.messages.recv_timeout(left);
        let message = message.unwrap_or_else(|_| panic!("timed out: {waits_for}"));
        if message["method"] == "textDocument/publishDiagnostics" {
            let params = &message["params"];
            let found = params["diagnostics"].as_array().unwrap().clone();
            self.diagnostics.insert(params["uri"].as_str().unwrap().to_string(), found);
        }
        message
    }

    /// The next message that the server shows to the user.
    #[track_caller]
    fn message(&mut self) -> Json {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let message = self.receive(deadline, "a message to the user");
            if message["method"] == "window/showMessage" {
                return message["params"].clone();
            }
        }
    }

    #[track_caller]
    fn request(&mut self, method: &str, params: Json) -> Json {
        self.ask(method, params).unwrap_or_else(|error| panic!("{method}: {error}"))
    }

    /// The answer to a request, or the message of its error.
    #[track_caller]
    fn ask(&mut self, method: &str, params: Json) -> Result<Json, String> {
        self.requests += 1;
        let id = self.requests;
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let message = self.receive(deadline, method);
            if message["id"] == id && message.get("method").is_none() {
                return match message.get("error") {
                    Some(error) => Err(error["message"].as_str().unwrap().to_string()),
                    None => Ok(message["result"].clone()),
                };
            }
        }
    }

    fn open_file(&mut self, path: &str) {
        let text = self.project.read(path);
        self.open_text(path, &text);
    }

    /// Opens a file with a text that need not be on disk.
    fn open_text(&mut self, path: &str, text: &str) {
        let document = json!({ "uri": self.uri(path), "languageId": "lua", "version": 1, "text": text });
        self.texts.insert(path.to_string(), text.to_string());
        self.notify("textDocument/didOpen", json!({ "textDocument": document }));
    }

    fn change(&mut self, path: &str, text: &str) {
        self.texts.insert(path.to_string(), text.to_string());
        let document = json!({ "uri": self.uri(path), "version": 2 });
        let params = json!({ "textDocument": document, "contentChanges": [{ "text": text }] });
        self.notify("textDocument/didChange", params);
    }

    fn save(&mut self, path: &str, text: &str) {
        self.change(path, text);
        self.project.write(path, text);
        self.notify("textDocument/didSave", json!({ "textDocument": { "uri": self.uri(path) } }));
    }

    fn shown(&self) -> Vec<String> {
        self.shown_in(INIT)
    }

    /// The diagnostics of a file, each as `<start>-<end> <severity> <code>`, from 0.
    fn shown_in(&self, path: &str) -> Vec<String> {
        let place = |place: &Json| format!("{}:{}", place["line"], place["character"]);
        let show = |one: &Json| {
            let severity = if one["severity"] == 1 { "ERROR" } else { "WARN" };
            let range = &one["range"];
            let code = one["code"].as_str().unwrap();
            format!("{}-{} {severity} {code}", place(&range["start"]), place(&range["end"]))
        };
        let found = self.diagnostics.get(&self.uri(path));
        found.map_or_else(Vec::new, |found| found.iter().map(show).collect())
    }

    #[track_caller]
    fn waits_until_shown(&mut self, wanted: &[&str]) {
        self.waits_until_shown_in(INIT, wanted);
    }

    #[track_caller]
    fn waits_until_shown_in(&mut self, path: &str, wanted: &[&str]) {
        let deadline = Instant::now() + TIMEOUT;
        while self.shown_in(path) != wanted {
            let message = format!("{wanted:?}, while it shows {:?}", self.shown_in(path));
            self.receive(deadline, &message);
        }
    }

    /// Asks about the cursor in `marked`, which is a line of `INIT`.
    #[track_caller]
    fn ask_line(&mut self, method: &str, marked: &str) -> Json {
        let (line, mut position) = cursor(marked);
        let row = self.texts[INIT].lines().position(|other| other == line);
        position["line"] = json!(row.unwrap_or_else(|| panic!("no line {line}")));
        let params = json!({ "textDocument": { "uri": self.uri(INIT) }, "position": position });
        self.request(method, params)
    }

    /// Asks about the cursor in `marked`, which becomes the text of `INIT`.
    #[track_caller]
    fn ask_text(&mut self, method: &str, marked: &str) -> Json {
        let (text, position) = cursor(marked);
        self.change(INIT, &text);
        let params = json!({ "textDocument": { "uri": self.uri(INIT) }, "position": position });
        self.request(method, params)
    }

    #[track_caller]
    fn hover(&mut self, marked: &str) -> Option<String> {
        let answer = self.ask_line("textDocument/hover", marked);
        answer.pointer("/contents/value").map(|value| value.as_str().unwrap().to_string())
    }

    /// Hover on the cursor shows this Lua code.
    #[track_caller]
    fn hovers(&mut self, marked: &str, code: &str) {
        assert_eq!(self.hover(marked), Some(lua_block(code)), "{marked}");
    }

    /// What the server offers at the cursor, by its label.
    #[track_caller]
    fn completions(&mut self, marked: &str) -> BTreeMap<String, Json> {
        let answer = self.ask_text("textDocument/completion", marked);
        let items = answer.as_array().cloned().unwrap_or_default();
        items.into_iter().map(|item| (item["label"].as_str().unwrap().to_string(), item)).collect()
    }

    #[track_caller]
    fn labels(&mut self, marked: &str) -> String {
        self.completions(marked).into_keys().collect::<Vec<_>>().join(" ")
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.server.kill();
        let _ = self.server.wait();
    }
}

fn lua_block(code: &str) -> String {
    format!("```lua\n{code}\n```")
}

// ----------------------------------------------------------------------------
// Diagnostics
// ----------------------------------------------------------------------------

#[test]
fn shows_the_findings_of_a_file_when_it_opens_and_again_when_it_is_saved() {
    let mut client = Client::open(&[(INIT, "local unused = 1\nprint('é𝄞', missing)\n")]);
    client.waits_until_shown(&["0:6-0:12 WARN unused-local", "1:13-1:20 ERROR undefined-global"]);
    client.save(INIT, "print(missing)\n");
    client.waits_until_shown(&["0:6-0:13 ERROR undefined-global"]);
    client.save(INIT, "print(1)\n");
    client.waits_until_shown(&[]);
}

#[test]
fn shows_findings_with_the_levels_of_the_manifest_and_follows_a_change_to_it() {
    let manifest = |level: &str| json!({ "name": "demo", "diagnostics": { "unused-local": level } }).to_string();
    let source = "local unused = 1\n";
    let mut client = Client::open_project(Project::new(&[("nvelope.json", &manifest("error")), (INIT, source)]));
    client.waits_until_shown(&["0:6-0:12 ERROR unused-local"]);
    client.project.write("nvelope.json", &manifest("off"));
    client.save(INIT, source);
    client.waits_until_shown(&[]);
}

#[test]
fn shows_the_findings_of_unsaved_text_in_every_file_that_it_changes() {
    let other = "lua/demo/other.lua";
    let mut client = Client::open(&[
        (INIT, "local other = require 'demo.other'\nprint(other.count + 1)\n"),
        (other, "return { count = 1 }\n"),
    ]);
    client.open_file(other);
    client.change(other, "return { count = true }\n");
    client.waits_until_shown(&["1:6-1:17 ERROR operand-type-mismatch"]);
    client.change(other, "return { count = 2 }\n");
    client.waits_until_shown(&[]);
}

/// `helper.go` looks unused while the file that uses it does not parse.
#[test]
fn leaves_other_files_alone_while_unsaved_text_does_not_parse() {
    let helper = "lua/demo/_helper.lua";
    let used = "local M = {}\nfunction M.go() end\nreturn M\n";
    let mut client =
        Client::open(&[(INIT, "local helper = require 'demo._helper'\nhelper.go()\n"), (helper, used)]);
    let broken = "local helper = require 'demo._helper'\nlocal x =\nhelper.go(\n";
    client.change(INIT, broken);
    client.waits_until_shown(&["3:0-3:0 ERROR syntax"]);
    assert_eq!(client.shown_in(helper), [""; 0]);

    client.open_file(helper);
    client.change(helper, &format!("{used}print(missing)\n"));
    client.waits_until_shown_in(helper, &["3:0-3:5 ERROR syntax"]);
    client.change(helper, &format!("print(missing)\n{used}"));
    client.waits_until_shown_in(helper, &["0:6-0:13 ERROR undefined-global", "2:9-2:13 WARN unused-function"]);
    client.change(helper, used);
    client.waits_until_shown_in(helper, &["1:9-1:13 WARN unused-function"]);

    client.change(INIT, "local helper = require 'demo._helper'\nhelper.go()\n");
    client.waits_until_shown(&[]);
    client.waits_until_shown_in(helper, &[]);
    client.save(INIT, broken);
    client.waits_until_shown_in(helper, &["1:9-1:13 WARN unused-function"]);
}

#[test]
fn shows_the_findings_of_the_file_on_disk_when_unsaved_text_goes_away() {
    let mut client = Client::open(&[(INIT, "print(1)\n")]);
    client.change(INIT, "print(missing)\n");
    client.waits_until_shown(&["0:6-0:13 ERROR undefined-global"]);
    client.notify("textDocument/didClose", json!({ "textDocument": { "uri": client.uri(INIT) } }));
    client.waits_until_shown(&[]);
}

#[test]
fn shows_the_findings_of_a_new_file_before_it_is_on_disk() {
    let new = "lua/demo/new.lua";
    let mut client = Client::open(&[(INIT, "print(1)\n")]);
    client.open_text(new, "print(missing)\n");
    client.waits_until_shown_in(new, &["0:6-0:13 ERROR undefined-global"]);
    client.change(new, "--- @diagnostic disable-next-line: undefined-global\nprint(1)\n");
    client.waits_until_shown_in(new, &["0:0-0:51 WARN unused-disable"]);
    client.notify("textDocument/didClose", json!({ "textDocument": { "uri": client.uri(new) } }));
    client.waits_until_shown_in(new, &[]);
}

/// A check skips these files on disk too.
#[test]
fn shows_no_findings_of_a_new_file_that_the_project_does_not_own() {
    let mut client = Client::open(&[(INIT, "print(1)\n")]);
    let others = [".hidden.lua", "dist/new.lua", "lua/demo/vendor/new.lua", "notes.txt"];
    for path in others {
        client.open_text(path, "print(missing)\n");
    }
    client.change(INIT, "print(missing)\n");
    client.waits_until_shown(&["0:6-0:13 ERROR undefined-global"]);
    for path in others {
        assert!(client.shown_in(path).is_empty(), "{path}");
    }
}

#[test]
fn follows_the_libraries_that_the_manifest_names() {
    let mut client = Client::open(&[(INIT, "print(vim.NIL)\n")]);
    assert!(client.hover("print(v|im.NIL)").is_some());
    assert!(client.shown().is_empty());
    client.project.write("nvelope.json", r#"{ "name": "demo" }"#);
    client.save(INIT, "print(vim.NIL)\n");
    client.waits_until_shown(&["0:6-0:9 ERROR undefined-global"]);
}

const WITH_PLUGINS: &str = r#"{ "name": "demo", "libs": ["neovim", "neovim-plugins"] }"#;

#[test]
fn sees_a_plugin_that_is_installed_while_it_runs() {
    let source = "print(require 'tree')\n";
    let mut client = Client::open_project(Project::new(&[("nvelope.json", WITH_PLUGINS), (INIT, source)]));
    client.waits_until_shown(&["0:14-0:20 ERROR unresolved-require"]);
    client.project.write_beside(&format!("{}/lazy/tree.nvim/lua/tree.lua", data_of("nvim")), "return {}\n");
    client.save(INIT, source);
    client.waits_until_shown(&[]);
}

#[cfg(unix)]
#[test]
fn does_not_read_the_project_as_a_plugin_too() {
    let text = |kind: &str| format!("print(missing)\n--- @class demo.Size\n--- @field size {kind}\n");
    let project = Project::new(&[("nvelope.json", WITH_PLUGINS), (INIT, &text("integer"))]);
    let lazy = project.beside(&format!("{}/lazy", data_of("nvim")));
    std::fs::create_dir_all(&lazy).unwrap();
    std::os::unix::fs::symlink(&project.root, format!("{lazy}/demo.nvim")).unwrap();
    let mut client = Client::open_project(project);
    client.waits_until_shown(&["0:6-0:13 ERROR undefined-global"]);
    client.change(INIT, &format!("\n{}", text("string")));
    client.save("lua/demo/other.lua", "return {}\n");
    client.waits_until_shown(&["1:6-1:13 ERROR undefined-global"]);
}

// ----------------------------------------------------------------------------
// Hover
// ----------------------------------------------------------------------------

const DEMO: &str = "\
local M = {}

--- @class demo.Box
--- @field name? string
--- @field size integer
--- @field words string[]

--- Reads a box.
---
---     M.read(box)
--- @param box demo.Box
function M.read(box)
  local size = box.size
  if box.name then print('é𝄞', box.name) end
  for _, word in ipairs(box.words) do print(word) end
  return size, 'x'
end

local function wait() coroutine.yield() end
M.stop = { force = true, wait = wait }
print(('x'):rep(2), M.read)
return M
";

#[test]
fn shows_the_type_of_each_name() {
    let mut client = Client::open(&[(INIT, DEMO)]);
    for (marked, code) in [
        ("  local si|ze = box.size", "size: integer"),
        ("  local size = box.siz|e", "size: integer"),
        (
            "  local size = b|ox.size",
            "box: demo.Box {\n  name?: string,\n  size: integer,\n  words: string[],\n}",
        ),
        ("  if box.na|me then print('é𝄞', box.name) end", "name: string?"),
        ("  if box.name then print('é𝄞', box.na|me) end", "name: string"),
        ("  for _, wo|rd in ipairs(box.words) do print(word) end", "word: string"),
        ("M.stop = { fo|rce = true, wait = wait }", "force: true"),
        ("local function wa|it() coroutine.yield() end", "wait: async fun()"),
    ] {
        client.hovers(marked, code);
    }
    assert_eq!(client.hover("  return size, |'x'"), None);
}

#[test]
fn shows_what_a_function_returns_and_the_text_above_it() {
    let mut client = Client::open(&[(INIT, DEMO)]);
    let block = lua_block("read: fun(box: demo.Box): integer, 'x'");
    let wanted = Some(format!("{block}\n\nReads a box.\n\n    M.read(box)"));
    assert_eq!(client.hover("function M.re|ad(box)"), wanted);
    assert_eq!(client.hover("print(('x'):rep(2), M.re|ad)"), wanted);
    contains(&client.hover("print(('x'):re|p(2), M.read)").unwrap(), "rep: fun(");
}

#[test]
fn shows_a_function_whose_calls_the_check_reads_in_its_own_way() {
    let lines = [
        ("|assert(x)", "assert"),
        ("|pcall(print)", "pcall"),
        ("|setmetatable({}, {})", "setmetatable"),
        ("|require 'demo.other'", "require"),
        ("for _ in |ipairs {} do end", "ipairs"),
        ("print(|select(1, 2))", "select"),
    ];
    let source: String = lines.iter().map(|(line, _)| line.replace('|', "") + "\n").collect();
    let mut client =
        Client::open(&[(INIT, &format!("local x = 1\n{source}")), ("lua/demo/other.lua", "return 1\n")]);
    for (line, name) in lines {
        contains(&client.hover(line).unwrap_or_default(), &format!("{name}: fun("));
    }
}

#[test]
fn reads_the_unsaved_text_also_when_it_does_not_parse() {
    let mut client = Client::open(&[
        (INIT, "return require 'demo.other'\n"),
        ("lua/demo/other.lua", "return { count = 1 }\n"),
    ]);
    client.change(INIT, "local other = require 'demo.other'\nlocal n = other.count\nlocal broken = other.\n");
    client.hovers("local |n = other.count", "n: integer");
    client.change(INIT, "local n = 'text'\nprint(n)\n");
    client.hovers("print(|n)", "n: 'text'");
}

#[test]
fn reads_a_position_in_utf_16_units() {
    let mut client = Client::open(&[(INIT, "local n, m = 1, 'text'\nprint('𝄞𝄞𝄞', n, m)\n")]);
    client.hovers("print('𝄞𝄞𝄞', |n, m)", "n: 1");
}

#[test]
fn forgets_the_unsaved_text_of_a_file_that_closes() {
    let other = "lua/demo/other.lua";
    let mut client =
        Client::open(&[(INIT, "local other = require 'demo.other'\nprint(other)\n"), (other, "return 1\n")]);
    client.open_file(other);
    client.change(other, "return 'text'\n");
    client.hovers("print(ot|her)", "other: 'text'");
    client.notify("textDocument/didClose", json!({ "textDocument": { "uri": client.uri(other) } }));
    client.hovers("print(ot|her)", "other: 1");
}

#[test]
fn follows_a_change_to_another_file_once_that_file_is_saved() {
    let other = "lua/demo/other.lua";
    let mut client = Client::open(&[
        (INIT, "local other = require 'demo.other'\nprint(other.count + 1)\n"),
        (other, "return { count = 1 }\n"),
    ]);
    client.hovers("print(other.cou|nt + 1)", "count: integer");
    assert!(client.shown().is_empty());
    client.open_file(other);
    client.save(other, "return { count = true }\n");
    client.hovers("print(other.cou|nt + 1)", "count: boolean");
    client.waits_until_shown(&["1:6-1:17 ERROR operand-type-mismatch"]);
}

#[cfg(target_os = "linux")]
#[test]
fn answers_everything_in_one_process() {
    let mut client = Client::open(&[(INIT, "local n = 1\nprint(m)\n")]);
    client.waits_until_shown(&["0:6-0:7 WARN unused-local", "1:6-1:7 ERROR undefined-global"]);
    client.hovers("local |n = 1", "n: 1");
    let threads = std::fs::read_dir(format!("/proc/{}/task", client.server.id())).unwrap();
    for thread in threads {
        let children = std::fs::read_to_string(thread.unwrap().path().join("children")).unwrap();
        assert_eq!(children, "");
    }
}

/// The server reads the other file about when it has to answer.
#[test]
fn answers_about_a_file_soon_after_an_edit_of_another_file() {
    let other = "lua/demo/other.lua";
    let mut client = Client::open(&[(INIT, "local n = 1\nprint(n)\n"), (other, "return 1\n")]);
    client.open_file(other);
    client.change(other, "return 2\n");
    std::thread::sleep(Duration::from_millis(200));
    client.hovers("local |n = 1", "n: 1");
}

// ----------------------------------------------------------------------------
// Completion
// ----------------------------------------------------------------------------

const METHOD: u32 = 2;
const FUNCTION: u32 = 3;
const FIELD: u32 = 5;

fn empty() -> Client {
    Client::open(&[(INIT, "return 1\n")])
}

#[test]
fn offers_the_fields_of_what_is_before_the_cursor_in_code_that_is_not_complete() {
    let mut client = empty();
    for line in [
        "foo.|",
        "foo.a|",
        "local x = foo.|",
        "print(foo.|",
        "print(foo.|)",
        "if foo.| then end",
        "if c then foo.|",
        "if foo.|",
        "foo.|\n  local y = 2",
        "foo.|\n  y = 2",
        "foo.|\n  print(1)",
        "local t = { x = foo.|\n  y = 2 }",
        "on(function() foo.|",
        "foo.| = 3",
        "local s = \"𝄞\" .. foo.|",
        "(foo).|",
        "get().|",
        "list[1].|",
        "maybe.|",
        "maybe?.|",
        "if maybe then print(maybe.|) end",
    ] {
        let text = format!(
            "\
local foo = {{ a = 1, sub = {{ b = 2 }} }}
local list = {{ foo }}
local function get() return foo end
--- @param c boolean
--- @param maybe {{ a: integer, sub: table }}?
--- @param on fun(run: fun())
local function f(c, maybe, on)
  {line}
  return c
end
return f"
        );
        assert_eq!(client.labels(&text), "a sub", "{line}");
    }
    assert_eq!(client.labels("local foo = { sub = { b = 2 } }\nfoo.sub.|"), "b");
    let after_two_dots = client.completions("local foo = { sub = 1 }\nprint(foo .. |");
    assert!(!after_two_dots.contains_key("sub"));
    for text in ["local foo = 1.|", "local s = 'foo.|'", "local foo = { a = 1 }\n-- foo.|"] {
        assert_eq!(client.labels(text), "", "{text}");
    }
}

#[test]
fn offers_names_after_the_last_statement_of_a_block_which_leaves_its_result_alone() {
    let mut client = empty();
    let foo = "local foo = { a = 1, sub = 2 }\n";
    assert_eq!(client.labels(&format!("{foo}return foo\nfoo.|")), "a sub");
    assert_eq!(client.labels(&format!("{foo}return foo\n\nlocal x = foo.|\n")), "a sub");
    let inside =
        "local function f()\n  return 1\n  foo.|\nend\nlocal function g() return foo end\nreturn f, g";
    assert_eq!(client.labels(&format!("{foo}{inside}")), "a sub");
    client.hovers("local function |f()", "f: fun(): 1");
    client.hovers("local function |g() return foo end", "g: fun(): { a: integer, sub: integer }");
}

#[test]
fn offers_only_what_can_be_called_with_the_value_after_a_colon() {
    let class = "\
--- @class demo.Animal
--- @field name string
local Animal = {}
Animal.__index = Animal
function Animal:speak() return self.name end
--- @param name string
--- @return demo.Animal
function Animal.new(name) return setmetatable({ name = name }, Animal) end
--- @class demo.Dog: demo.Animal
local Dog = {}
function Dog:fetch() return 1 end
--- @param dog demo.Dog
local function f(dog)
  dogCURSOR
  print(1)
end
return f";
    let mut client = empty();
    assert_eq!(client.labels(&class.replace("CURSOR", ":|")), "fetch speak");
    assert_eq!(client.labels(&class.replace("CURSOR", ":sp|")), "fetch speak");
    assert_eq!(client.labels(&class.replace("CURSOR", ".|")), "__index fetch name new speak");
    let text = client.completions("local s = 'x'\ns:|");
    assert_eq!(text["upper"]["kind"], METHOD);
    assert!(!text.contains_key("char"));
    assert!(text.contains_key("format"));
}

#[test]
fn offers_what_modules_and_the_parts_of_neovim_hold() {
    let other = "\
local M = { count = 1, ['a b'] = 2, ['end'] = 3 }
--- Runs it.
function M.run() end
return M
";
    let mut client = Client::open(&[(INIT, "return 1\n"), ("lua/demo/other.lua", other)]);
    let found = client.completions("local other = require 'demo.other'\nother.|");
    assert_eq!(found.keys().collect::<Vec<_>>(), ["count", "run"]);
    assert_eq!(found["count"]["detail"], "integer");
    assert_eq!(found["run"]["detail"], "fun()");
    assert_eq!(client.completions("vim.api.|")["nvim_get_current_buf"]["kind"], FUNCTION);
    let parts = client.completions("vim.|");
    for part in ["api", "fn", "split", "uv"] {
        assert!(parts.contains_key(part), "{part}");
    }
    assert!(client.completions("string.|").contains_key("format"));
}

#[test]
fn offers_the_variables_in_scope_and_the_globals() {
    let mut client = empty();
    let mut at = |line: &str| {
        client.completions(&format!(
            "\
local before = {{ a = 1 }}
local function helper() return 1 end
local Class = {{}}
do local hidden = 1; print(hidden) end
function Class:method(param)
  for index = 1, 3 do
    {line}
  end
  local later = 1
  return later
end
local last = 1
return {{ helper, last }}"
        ))
    };
    for line in [
        "be|",
        "b|\n    print(1)",
        "local x = be|",
        "print(be|",
        "print(1, be|)",
        "if be|",
        "if be| then end",
        "local t = { be| }",
        "local t = { be|",
        "be| = 1",
        "return be|",
        "return 1\n    be|",
        "print(|)",
        "local x = |",
        "|",
    ] {
        let found = at(line);
        for name in
            ["before", "helper", "Class", "self", "param", "index", "assert", "debug", "vim", "print"]
        {
            assert!(found.contains_key(name), "{line}: no {name}");
        }
        for name in ["hidden", "later", "last", "x", "be", "_"] {
            assert!(!found.contains_key(name), "{line}: {name}");
        }
    }
    let found = at("be|");
    assert_eq!(found["helper"]["detail"], "fun(): 1");
    assert_eq!(found["index"]["detail"], "integer");
    assert_eq!(found["helper"]["kind"], FUNCTION);
    let sort_text = |name: &str| found[name]["sortText"].as_str().unwrap();
    assert!(sort_text("before") < sort_text("assert"), "globals come first");
    for line in [
        "-- be|",
        "print('be|')",
        "local be|",
        "local function be|() end",
        "local t = { be| = 1 }",
        "goto be|",
        "print(12|)",
        "end|",
    ] {
        assert!(at(line).is_empty(), "{line}");
    }
}

const WINDOW: &str = "\
--- @class demo.Base
--- @field id integer
--- @class demo.Window: demo.Base
--- @field title string The text at the top.
--- @field keys? string[]
--- @field on_close? fun(code: integer)
--- @generic T
--- @param make fun(props: T)
--- @param props T
local function h(make, props) make(props) end
--- @param props demo.Window
local function Window(props) print(props) end
--- @param a integer
--- @param opts? demo.Window
local function open(a, opts) print(a, opts) end
local list = {}
";

#[test]
fn offers_the_fields_that_a_table_can_have_where_a_key_can_be() {
    let mut client = empty();
    let mut fields = |line: &str| {
        let found = client.completions(&format!("{WINDOW}{line}\nreturn {{ h, open, Window, list }}"));
        let names = ["id", "keys", "on_close", "title"].into_iter();
        names.filter(|name| found.contains_key(*name)).collect::<Vec<_>>().join(" ")
    };
    for line in [
        "open(1, { | })",
        "open(1, {|})",
        "open(1, { ti| })",
        "open(1, { ti|",
        "open(1, {\n  ti|\n})",
        "open(1, {\n  -- why\n  ti|\n})",
        "h(Window, { ti| })",
        "--- @type demo.Window\nlocal w = { ti| }",
        "--- @type demo.Window[]\nlocal w = { { ti| } }",
        "--- @type demo.Window?\nlocal w = { ti| }",
        "--- @return demo.Window\nlocal function get() return { ti| } end\nget()",
    ] {
        assert_eq!(fields(line), "id keys on_close title", "{line}");
    }
    for line in [
        "open(1, { id = 1, title = 'x', | })",
        "open(1, { id = 1, title = 'x', k| })",
        "open(1, { id = 1; k|\n  title = 'x' })",
        "open(1, { k|\n  title = 'x', id = 1 })",
        "open(1, { ke|ys = {}, id = 1, title = 'x' })",
    ] {
        assert_eq!(fields(line), "keys on_close", "{line}");
    }
    for line in [
        "open(1, { title = ti| })",
        "open(1, { title = | })",
        "open(1, { list.ti| })",
        "open(1, { 'ti|' })",
        "open(1, { -- ti|\n })",
        "open(1, { 12| })",
        "open(1, { [ti|] = 1 })",
        "open(1, { keys = { ti| } })",
        "open(1, { on_close = function() ti| end })",
        "open(ti|)",
        "local w = { ti| }",
    ] {
        assert_eq!(fields(line), "", "{line}");
    }
}

#[test]
fn offers_a_field_with_its_type_and_text_before_the_variables() {
    let mut client = empty();
    let found = client.completions(&format!("{WINDOW}open(1, {{ | }})"));
    assert_eq!(found["title"]["kind"], FIELD);
    assert_eq!(found["title"]["detail"], "string");
    assert_eq!(found["title"]["documentation"]["value"], "The text at the top.");
    assert_eq!(found["on_close"]["detail"], "(fun(code: integer))?");
    assert!(found["on_close"].get("documentation").is_none());
    let sort_text = |name: &str| found[name]["sortText"].as_str().unwrap();
    assert!(sort_text("title") < sort_text("Window"), "variables come first");
}

#[test]
fn offers_the_fields_of_each_alternative_that_the_table_can_still_be() {
    let mut client = empty();
    let mut fields = |line: &str| {
        let found = client.completions(&format!(
            "\
--- @param shape demo.Shape
local function draw(shape) print(shape) end
{line}
--- @alias demo.Shape {{ kind: 'circle', radius: number }}|{{ kind: 'box', width: number }}"
        ));
        let names = ["kind", "radius", "width"].into_iter();
        names.filter(|name| found.contains_key(*name)).collect::<Vec<_>>().join(" ")
    };
    assert_eq!(fields("draw { | }"), "kind radius width");
    assert_eq!(fields("draw { kind = 'box', | }"), "width");
}

const MODULES: [(&str, &str); 6] = [
    (INIT, "return 1\n"),
    ("lua/demo/other.lua", "return 1\n"),
    ("lua/demo/deep/init.lua", "return 1\n"),
    ("lua/demo/vendor/dep.lua", "return 1\n"),
    ("lua/demo/types.build.lua", "return 1\n"),
    ("spec/helper.lua", "return 1\n"),
];

#[test]
fn offers_the_modules_that_a_require_can_load() {
    let mut client = Client::open(&MODULES);
    for line in [
        "local x = require '|'",
        "local x = require '|",
        "local x = require('|",
        "local x = require('|)",
        "local x = require(\"demo.|\")",
        "local x = require 'demo.|\nprint(x)",
        "local x = require('de|mo.other').run()",
        "local load = require\nlocal x = load 'demo.|'",
        "local ok, x = pcall(require, 'demo.|')",
        "local ok, x = pcall(require, '|",
        "local load = require\nlocal ok, x = pcall(load, '|')",
    ] {
        let found = client.completions(line);
        let own: Vec<_> = found.keys().filter(|name| name.starts_with("demo")).collect();
        assert_eq!(own, ["demo.deep", "demo.other", "demo.vendor.dep"], "{line}");
        for name in ["ffi", "string.buffer", "vim.lsp"] {
            assert!(found.contains_key(name), "{line}: {name}");
        }
        for name in ["spec.helper", "nvl.test", "print", "vim.lsp._watchfiles"] {
            assert!(!found.contains_key(name), "{line}: {name}");
        }
    }
    for line in [
        "print '|'",
        "print '|",
        "pcall(print, '|')",
        "pcall(require, 'demo.other', '|')",
        "pcall('|')",
        "require('demo.other', '|')",
        "local x = '|'",
        "require 'demo.other' .. '|'",
    ] {
        assert_eq!(client.labels(line), "", "{line}");
    }
}

#[test]
fn puts_a_module_in_the_place_of_the_whole_name() {
    let mut client = Client::open(&MODULES);
    for (line, wanted) in [
        ("local x = print('é', require 'demo.|')", "local x = print('é', require 'demo.other')"),
        ("local x = require 'de|mo.gone'", "local x = require 'demo.other'"),
        ("local x = require('demo.|)", "local x = require('demo.other)"),
    ] {
        let found = client.completions(line);
        let edits = json!([found["demo.other"]["textEdit"]]);
        assert_eq!(edited(&cursor(line).0, &edits), wanted);
    }
}

#[test]
fn offers_a_spec_the_modules_that_only_it_can_load() {
    let mut client = Client::open(&MODULES);
    client.open_file("spec/helper.lua");
    let (text, position) = cursor("require '|'");
    let uri = client.uri("spec/helper.lua");
    client.change("spec/helper.lua", &text);
    let params = json!({ "textDocument": { "uri": uri }, "position": position });
    let found = client.request("textDocument/completion", params);
    let labels: Vec<_> = found.as_array().unwrap().iter().map(|item| item["label"].as_str().unwrap()).collect();
    for name in ["demo", "demo.other", "nvl.test"] {
        assert!(labels.contains(&name), "{name}");
    }
    assert!(!labels.contains(&"spec.helper"), "a module cannot load itself");
    assert_eq!(found[0]["label"], "demo.deep");
    assert_eq!(found[0]["detail"], "lua/demo/deep/init.lua");
}

#[test]
fn leaves_the_project_as_it_is() {
    let mut client = empty();
    assert_eq!(client.labels("local foo = { a = 1 }\nfoo.|\ny = 2"), "a");
    client.hovers("|y = 2", "y: 2");
}

// ----------------------------------------------------------------------------
// Signature help
// ----------------------------------------------------------------------------

impl Client {
    #[track_caller]
    fn signature_help(&mut self, marked: &str) -> Json {
        self.ask_text("textDocument/signatureHelp", marked)
    }

    /// The signature of the call around the cursor, with `<` and `>` around the parameter
    /// that the cursor is at.
    #[track_caller]
    fn signature(&mut self, marked: &str) -> Option<String> {
        let help = self.signature_help(marked);
        let shown = help.get("signatures")?.get(help["activeSignature"].as_u64()? as usize)?;
        let label = shown["label"].as_str()?;
        let active = help["activeParameter"].as_u64().unwrap() as usize;
        let Some(range) = shown.pointer(&format!("/parameters/{active}/label")) else {
            return Some(label.to_string());
        };
        let (start, stop) = (byte_at(label, &range[0]), byte_at(label, &range[1]));
        Some(format!("{}<{}>{}", &label[..start], &label[start..stop], &label[stop..]))
    }

    #[track_caller]
    fn signs(&mut self, marked: &str, wanted: &str) {
        assert_eq!(self.signature(marked).as_deref(), Some(wanted), "{marked}");
    }
}

#[test]
fn shows_the_call_around_the_cursor_and_the_argument_that_it_is_at() {
    let add = "\
--- Adds things.
--- @param a integer
--- @param b? string
--- @return boolean
local function add(a, b) return a == b end
local t = { add = add, list = { add } }
local function get() return add end
";
    let (first, second) =
        ("add(<a: integer>, b?: string): boolean", "add(a: integer, <b?: string>): boolean");
    let mut client = empty();
    for (line, wanted) in [
        ("add(|", first),
        ("add(|)", first),
        ("add(1|)", first),
        ("add(1,|", second),
        ("add(1, |", second),
        ("add(1, |)", second),
        ("add(1, \"é, 𝄞, |\")", second),
        ("add((1), { 1, 2, |", second),
        ("add(|, 2)", first),
        ("add(1, 2, |)", "add(a: integer, b?: string): boolean"),
        ("local x = add(1, |\nlocal y = 2", second),
        ("if add(1, | then end", second),
        ("print(1, add(|", first),
        ("add(tostring(1), |", second),
        ("t.add(1, |", second),
        ("add(1, function() add(| end)", first),
        ("return 1\nadd(|", first),
        ("t.list[1](|", "fun(<a: integer>, b?: string): boolean"),
        ("get()(|", "fun(<a: integer>, b?: string): boolean"),
    ] {
        client.signs(&format!("{add}{line}"), wanted);
    }
    let help = client.signature_help(&format!("{add}add(|"));
    assert_eq!(
        help["signatures"][0]["documentation"],
        json!({ "kind": "markdown", "value": "Adds things." })
    );
    for line in [
        "add|",
        "add|(1)",
        "add(1)|",
        "-- add(|",
        "print \"|\"",
        "add(1, function() |  end)",
        "local n = 1; n(|",
        "local function f(|) end",
        "(1 + |)",
    ] {
        assert_eq!(client.signature(&format!("{add}{line}")), None, "{line}");
    }
}

/// An editor marks the first parameter when the marked one is not in the list.
#[test]
fn lists_no_parameters_for_an_argument_too_many() {
    let help = empty().signature_help("local function f(a) return a end\nf(1, |)");
    assert_eq!(help["signatures"][0]["label"], "f(a): 1");
    assert_eq!(help["signatures"][0]["parameters"], json!([]));
}

#[test]
fn shows_functions_of_lua_methods_and_each_overload() {
    let mut client = empty();
    client.signs("assert(|", "assert(<value: T>, message?: any, ...): T");
    client.signs("assert(1, 2, 3, |", "assert(value: T, message?: any, <...>): T");
    client.signs(
        "local s = 'x'\ns:rep(|",
        "rep(s: number|string, <count: integer>, separator?: string): string",
    );
    let overloaded = |line: &str| {
        format!(
            "\
--- @overload fun(a: string, b: integer): string
--- @param a integer
--- @return integer
local function f(a) return a end
--- @class demo.Callable
--- @overload fun(x: integer): string
--- @param c demo.Callable
local function g(c)
  {line}
end
return f, g"
        )
    };
    client.signs(&overloaded("f(|"), "f(<a: integer>): integer");
    let help = client.signature_help(&overloaded("f(|"));
    assert_eq!(help["signatures"].as_array().unwrap().len(), 2);
    client.signs(&overloaded("f(1, |"), "f(a: string, <b: integer>): string");
    client.signs(&overloaded("c(|"), "c(<x: integer>): string");
}

// ----------------------------------------------------------------------------
// Definitions
// ----------------------------------------------------------------------------

impl Client {
    /// Where the name at the cursor is defined, each place as `<path> <text from there on>`.
    /// The path is only the file's name outside the project.
    #[track_caller]
    fn definitions(&mut self, marked: &str) -> Vec<String> {
        let answer = self.ask_line("textDocument/definition", marked);
        let root = self.uri("");
        let show = |location: &Json| {
            let uri = location["uri"].as_str().unwrap();
            let start = &location["range"]["start"];
            let path = uri.strip_prefix("file://").unwrap();
            let path = if cfg!(windows) { &path[1..] } else { path };
            let text = read(path);
            let line = text.lines().nth(start["line"].as_u64().unwrap() as usize).unwrap();
            let name = uri.strip_prefix(&root).map(str::to_string);
            let name = name.unwrap_or_else(|| uri.rsplit('/').next().unwrap().replace(".gen.lua", ".lua"));
            format!("{name} {}", &line[byte_at(line, &start["character"])..])
        };
        answer.as_array().map_or_else(Vec::new, |found| found.iter().map(show).collect())
    }

    #[track_caller]
    fn defines(&mut self, marked: &str, wanted: &str) {
        assert_eq!(self.definitions(marked), [wanted], "{marked}");
    }
}

#[test]
fn finds_where_variables_fields_modules_and_globals_are_defined() {
    let main = "\
local other = require 'demo.other'
local settings = { size = 1, nested = { deep = 2 } }
settings.later = 3
local function helper(argument) return argument end
print(helper(settings.size), settings.later, settings.nested.deep)
print(other.run(), other.count, other.made)
--- @param box demo.Box
local function use(box) return box.width, box:grow(), box.name end
assert(use, 'é𝄞' .. settings.size)
print(vim.split('a', 'b'), ('x'):rep(2), vim.api.nvim_get_current_buf())
print(missing, helper.nothing)
local wide = { width = 1 } --- @type demo.Box
print(pcall(require, 'demo.other'))
return helper
";
    let other = "local M = { count = 1 }\nfunction M.run() end\nM.made = {}\nreturn M\n";
    let boxes = "\
--- @class demo.Base
--- @field name string

--- @class demo.Box: demo.Base
--- @field width integer
local Box = {}
function Box:grow() return self.width end
return Box
";
    let mut client =
        Client::open(&[(INIT, main), ("lua/demo/other.lua", other), ("lua/demo/box.lua", boxes)]);
    let size = "lua/demo/init.lua size = 1, nested = { deep = 2 } }";
    for (marked, wanted) in [
        ("local settings = { si|ze = 1, nested = { deep = 2 } }", size),
        ("local wide = { wi|dth = 1 } --- @type demo.Box", "lua/demo/box.lua width integer"),
        (
            "print(hel|per(settings.size), settings.later, settings.nested.deep)",
            "lua/demo/init.lua helper(argument) return argument end",
        ),
        (
            "local function helper(argument) return argu|ment end",
            "lua/demo/init.lua argument) return argument end",
        ),
        ("print(helper(settings.si|ze), settings.later, settings.nested.deep)", size),
        ("assert(use, 'é𝄞' .. settings.|size)", size),
        (
            "print(helper(settings.size), settings.la|ter, settings.nested.deep)",
            "lua/demo/init.lua later = 3",
        ),
        (
            "print(helper(settings.size), settings.later, settings.nested.de|ep)",
            "lua/demo/init.lua deep = 2 } }",
        ),
        ("local other = require 'demo|.other'", "lua/demo/other.lua local M = { count = 1 }"),
        ("print(pcall(require, 'demo|.other'))", "lua/demo/other.lua local M = { count = 1 }"),
        ("print(other.r|un(), other.count, other.made)", "lua/demo/other.lua run() end"),
        ("print(other.run(), other.co|unt, other.made)", "lua/demo/other.lua count = 1 }"),
        ("print(other.run(), other.count, other.ma|de)", "lua/demo/other.lua made = {}"),
        (
            "local function use(box) return box.wi|dth, box:grow(), box.name end",
            "lua/demo/box.lua width integer",
        ),
        (
            "local function use(box) return box.width, box:gr|ow(), box.name end",
            "lua/demo/box.lua grow() return self.width end",
        ),
        (
            "local function use(box) return box.width, box:grow(), box.na|me end",
            "lua/demo/box.lua name string",
        ),
        ("--- @param box demo.B|ox", "lua/demo/box.lua demo.Box: demo.Base"),
        ("ass|ert(use, 'é𝄞' .. settings.size)", "std.lua assert(value, message, ...) end"),
        (
            "print(vim.sp|lit('a', 'b'), ('x'):rep(2), vim.api.nvim_get_current_buf())",
            "shared.lua split(s, sep, opts)",
        ),
        (
            "print(vim.split('a', 'b'), ('x'):re|p(2), vim.api.nvim_get_current_buf())",
            "std.lua rep(s, count, separator) end",
        ),
        (
            "print(vim.split('a', 'b'), ('x'):rep(2), vim.api.nvim_get_curr|ent_buf())",
            "api.lua nvim_get_current_buf() end",
        ),
    ] {
        client.defines(marked, wanted);
    }
    for marked in ["print(mis|sing, helper.nothing)", "print(missing, helper.not|hing)", "re|turn helper"] {
        assert!(client.definitions(marked).is_empty(), "{marked}");
    }
}

#[test]
fn follows_a_definition_that_moves() {
    let path = "lua/demo/box.lua";
    let source = "\
--- @class demo.Box
--- @field width integer
local Box = {}
function Box:grow() return self.width end
local M = { count = 1 }
function M.run() end
--- @return demo.Box
function M.make() return Box end
return M
";
    let main = "\
local other = require 'demo.box'
local box = other.make()
return { box.width, box:grow(), other.count, other.run() }
";
    let mut client = Client::open(&[(INIT, main), (path, source)]);
    let finds_all = |client: &mut Client| {
        for (marked, wanted) in [
            ("return { box.wi|dth, box:grow(), other.count, other.run() }", "width integer"),
            (
                "return { box.width, box:gr|ow(), other.count, other.run() }",
                "grow() return self.width end",
            ),
            ("return { box.width, box:grow(), other.co|unt, other.run() }", "count = 1 }"),
            ("return { box.width, box:grow(), other.count, other.r|un() }", "run() end"),
        ] {
            client.defines(marked, &format!("{path} {wanted}"));
        }
    };
    finds_all(&mut client);
    client.open_file(path);
    client.save(path, &format!("\n\n-- moved\n{source}"));
    finds_all(&mut client);
}

// ----------------------------------------------------------------------------
// Highlights
// ----------------------------------------------------------------------------

const WRITE: u32 = 3;

impl Client {
    /// The lines that have a highlight for the name at the cursor, with `<name>` around each
    /// place that reads it, and `[name]` around each that writes it.
    #[track_caller]
    fn highlights(&mut self, marked: &str) -> Vec<String> {
        let answer = self.ask_line("textDocument/documentHighlight", marked);
        let mut lines: Vec<String> = self.texts[INIT].lines().map(str::to_string).collect();
        let mut changed = std::collections::BTreeSet::new();
        for one in answer.as_array().into_iter().flatten().rev() {
            let (start, end) = (&one["range"]["start"], &one["range"]["end"]);
            let row = start["line"].as_u64().unwrap() as usize;
            let line = &mut lines[row];
            let (start, end) = (byte_at(line, &start["character"]), byte_at(line, &end["character"]));
            let (open, close) = if one["kind"] == WRITE { ('[', ']') } else { ('<', '>') };
            line.insert(end, close);
            line.insert(start, open);
            changed.insert(row);
        }
        changed.into_iter().map(|row| lines[row].clone()).collect()
    }
}

#[test]
fn marks_each_use_of_a_variable_and_not_another_variable_with_its_name() {
    let source = "\
local size = 1
print('é𝄞', size, { size = 2 }.size)
size = size + 1
local function grow(size) return size * 2 end
made = size
print(made, grow(3))
return grow
";
    let mut client = Client::open(&[(INIT, source)]);
    let outer = [
        "local [size] = 1",
        "print('é𝄞', <size>, { size = 2 }.size)",
        "[size] = <size> + 1",
        "made = <size>",
    ];
    assert_eq!(client.highlights("local si|ze = 1"), outer);
    assert_eq!(client.highlights("made = |size"), outer);
    assert_eq!(
        client.highlights("local function grow(size) return si|ze * 2 end"),
        ["local function grow([size]) return <size> * 2 end"]
    );
    assert_eq!(client.highlights("print(ma|de, grow(3))"), ["[made] = size", "print(<made>, grow(3))"]);
    assert_eq!(
        client.highlights("return gr|ow"),
        ["local function [grow](size) return size * 2 end", "print(made, <grow>(3))", "return <grow>"]
    );
    assert!(client.highlights("ret|urn grow").is_empty());
}

#[test]
fn marks_each_use_of_a_field_and_not_a_field_of_another_table() {
    let source = "\
--- @class demo.Box
--- @field width integer
local Box = {}
function Box:grow() self.width = self.width + 1 end
--- @return demo.Box
local function make() return { width = 1, grow = Box.grow } end
local a, b = { width = 1 }, { width = 2 }
a.width = b.width
local box = make()
box:grow()
print(make().width, box.width, a.width)
make().width = 3
--- @class demo.Count
local Count = { total = 0 }
function Count:add() self.total = self.total + 1 end
--- @param one { x: integer, y: integer }
--- @param two { x: string }
--- @param other any
local function inline(one, two, other) return one.x, one.x, two.x, other.x end
print(inline)
print(string.rep('a', 2), ('b'):rep(3))
return Box
";
    let mut client = Client::open(&[(INIT, source)]);
    let of_box = [
        "function Box:grow() self.[width] = self.<width> + 1 end",
        "local function make() return { [width] = 1, grow = Box.grow } end",
        "print(make().<width>, box.<width>, a.width)",
        "make().[width] = 3",
    ];
    assert_eq!(client.highlights("print(make().width, box.wi|dth, a.width)"), of_box);
    assert_eq!(client.highlights("local function make() return { wi|dth = 1, grow = Box.grow } end"), of_box);
    assert_eq!(
        client.highlights("a.wi|dth = b.width"),
        [
            "local a, b = { [width] = 1 }, { width = 2 }",
            "a.[width] = b.width",
            "print(make().width, box.width, a.<width>)",
        ]
    );
    assert_eq!(
        client.highlights("box:gr|ow()"),
        [
            "function Box:[grow]() self.width = self.width + 1 end",
            "local function make() return { width = 1, [grow] = Box.<grow> } end",
            "box:<grow>()",
        ]
    );
    assert_eq!(
        client.highlights("local function inline(one, two, other) return one.|x, one.x, two.x, other.x end"),
        ["local function inline(one, two, other) return one.<x>, one.<x>, two.x, other.x end"]
    );
    let other = "local function inline(one, two, other) return one.x, one.x, two.x, other.|x end";
    assert!(client.highlights(other).is_empty());
    assert_eq!(
        client.highlights("local Count = { to|tal = 0 }"),
        [
            "local Count = { [total] = 0 }",
            "function Count:add() self.[total] = self.<total> + 1 end",
        ]
    );
    assert_eq!(
        client.highlights("print(string.re|p('a', 2), ('b'):rep(3))"),
        ["print(string.<rep>('a', 2), ('b'):<rep>(3))"]
    );
}

// ----------------------------------------------------------------------------
// References
// ----------------------------------------------------------------------------

impl Client {
    /// The lines that refer to the name at the cursor in `marked`, which is a line of `INIT`: each
    /// as `<file>:<line>`, with `<name>` around the places.
    #[track_caller]
    fn find_references(&mut self, marked: &str, with_definition: bool) -> Vec<String> {
        let (line, mut position) = cursor(marked);
        let row = self.texts[INIT].lines().position(|other| other == line);
        position["line"] = json!(row.unwrap_or_else(|| panic!("no line {line}")));
        let document = json!({ "uri": self.uri(INIT) });
        let context = json!({ "includeDeclaration": with_definition });
        let params = json!({ "textDocument": document, "position": position, "context": context });
        let answer = self.request("textDocument/references", params);
        let root = self.uri("lua/demo/");
        let mut marks: BTreeMap<(String, usize), Vec<(usize, char)>> = BTreeMap::new();
        for one in answer.as_array().unwrap() {
            let file = one["uri"].as_str().unwrap().strip_prefix(&root).unwrap().to_string();
            let (start, end) = (&one["range"]["start"], &one["range"]["end"]);
            let text = self.text_of(&file);
            let row = start["line"].as_u64().unwrap() as usize;
            let line = text.lines().nth(row).unwrap();
            let places = marks.entry((file, row)).or_default();
            places.push((byte_at(line, &start["character"]), '<'));
            places.push((byte_at(line, &end["character"]), '>'));
        }
        let show = |((file, row), mut places): ((String, usize), Vec<(usize, char)>)| {
            let mut line = self.text_of(&file).lines().nth(row).unwrap().to_string();
            places.sort();
            places.into_iter().rev().for_each(|(at, mark)| line.insert(at, mark));
            format!("{file}:{}: {line}", row + 1)
        };
        marks.into_iter().map(show).collect()
    }

    fn text_of(&self, file: &str) -> String {
        let path = format!("lua/demo/{file}");
        self.texts.get(&path).cloned().unwrap_or_else(|| self.project.read(&path))
    }

    #[track_caller]
    fn references(&mut self, marked: &str) -> Vec<String> {
        self.find_references(marked, true)
    }
}

#[test]
fn finds_each_use_of_a_field_in_every_file_and_in_comments() {
    let init = "\
--- @class demo.Box
--- @field size integer

local M = { size = 'of another table' }
--- @param box demo.Box
function M.show(box) return '𝄞', box.size, M.size end
return M
";
    let uses = "\
local demo = require 'demo'
local box = { size = 2 } --- @type demo.Box
demo.show(box)
return box['size'] + #demo.size
";
    let mut client = Client::open(&[(INIT, init), ("lua/demo/uses.lua", uses)]);
    assert_eq!(client.capabilities["referencesProvider"], true);
    let of_box = [
        "init.lua:2: --- @field <size> integer",
        "init.lua:6: function M.show(box) return '𝄞', box.<size>, M.size end",
        "uses.lua:2: local box = { <size> = 2 } --- @type demo.Box",
        "uses.lua:4: return box['<size>'] + #demo.size",
    ];
    let marked = "function M.show(box) return '𝄞', box.si|ze, M.size end";
    assert_eq!(client.references(marked), of_box);
    assert_eq!(client.references("--- @field si|ze integer"), of_box);
    assert_eq!(client.find_references(marked, false), of_box[1..]);
    let marked = "function M.sh|ow(box) return '𝄞', box.size, M.size end";
    assert_eq!(client.find_references(marked, false), ["uses.lua:3: demo.<show>(box)"]);
}

#[test]
fn finds_each_use_of_a_variable_a_global_and_a_type() {
    let init = "\
local size = 1
--- @param size integer
--- @return demo.Size
local function grow(size) return size * 2 end
made = grow(size) --- @type demo.Size
--- @generic T
--- @param item T
local function same(item) return item end
local Box = {}
function Box:own() return self end
return { same(size), Box }
";
    let other = "\
--- @alias demo.Size integer
local size = made --- @type demo.Size
return size
";
    let mut client = Client::open(&[(INIT, init), ("lua/demo/other.lua", other)]);
    let marked = "local function grow(size) return si|ze * 2 end";
    let parameter = ["init.lua:2: --- @param <size> integer", "init.lua:4: local function grow(<size>) return <size> * 2 end"];
    assert_eq!(client.references(marked), parameter);
    assert_eq!(
        client.find_references(marked, false),
        [parameter[0], "init.lua:4: local function grow(size) return <size> * 2 end"]
    );
    assert_eq!(
        client.references("ma|de = grow(size) --- @type demo.Size"),
        ["init.lua:5: <made> = grow(size) --- @type demo.Size", "other.lua:2: local size = <made> --- @type demo.Size"]
    );
    let of_type = [
        "init.lua:3: --- @return <demo.Size>",
        "init.lua:5: made = grow(size) --- @type <demo.Size>",
        "other.lua:1: --- @alias <demo.Size> integer",
        "other.lua:2: local size = made --- @type <demo.Size>",
    ];
    assert_eq!(client.references("--- @return demo.Si|ze"), of_type);
    assert_eq!(client.find_references("--- @return demo.Si|ze", false), [of_type[0], of_type[1], of_type[3]]);
    assert_eq!(client.references("function Box:own() return se|lf end"), ["init.lua:10: function Box:own() return <self> end"]);
    assert!(client.references("--- @param item |T").is_empty());
    assert!(client.references("local function same(item) ret|urn item end").is_empty());
}

/// A rename refuses each of these, but a person who only looks for them changes nothing.
#[test]
fn finds_the_uses_of_what_the_project_does_not_define() {
    let init = "\
local dep, data = require 'demo.vendor.dep', require 'demo.data'
print(dep.run, data.answer, ('a'):rep(2))
--- @param spot { row: integer }
return function(spot, unknown) return spot.row, unknown.row, unknown.rep end
";
    let mut client = Client::open(&[
        (INIT, init),
        ("lua/demo/other.lua", "print(require('demo.vendor.dep').run, string.rep('a', 2))\n"),
        ("lua/demo/vendor/dep.lua", "return { run = 1 }\n"),
        ("lua/demo/data.build.lua", "return { answer = 42 }\n"),
        ("lua/demo/data.lua", "return { answer = 42 }\n"),
    ]);
    assert_eq!(
        client.references("print(dep.r|un, data.answer, ('a'):rep(2))"),
        [
            "init.lua:2: print(dep.<run>, data.answer, ('a'):rep(2))",
            "other.lua:1: print(require('demo.vendor.dep').<run>, string.rep('a', 2))",
        ]
    );
    assert_eq!(
        client.references("print(dep.run, data.ans|wer, ('a'):rep(2))"),
        ["data.lua:1: return { <answer> = 42 }", "init.lua:2: print(dep.run, data.<answer>, ('a'):rep(2))"]
    );
    assert_eq!(
        client.references("print(dep.run, data.answer, ('a'):r|ep(2))"),
        [
            "init.lua:2: print(dep.run, data.answer, ('a'):<rep>(2))",
            "other.lua:1: print(require('demo.vendor.dep').run, string.<rep>('a', 2))",
        ]
    );
    assert_eq!(
        client.references("return function(spot, unknown) return spot.r|ow, unknown.row, unknown.rep end"),
        ["init.lua:4: return function(spot, unknown) return spot.<row>, unknown.row, unknown.rep end"]
    );
}

#[test]
fn finds_uses_while_a_file_is_half_written() {
    let other = "lua/demo/other.lua";
    let init = "local M = {}\nM.size = 1\nreturn M\n";
    let mut client = Client::open(&[(INIT, init), (other, "return require('demo').size\n")]);
    client.open_file(other);
    for rest in ["print(require('demo')['\n", "print(require('demo')['", "print(require('demo')[[["] {
        client.change(other, &format!("local size = require('demo').size\n{rest}"));
        assert_eq!(
            client.references("M.si|ze = 1"),
            ["init.lua:2: M.<size> = 1", "other.lua:1: local size = require('demo').<size>"],
            "{rest}"
        );
    }
}

// ----------------------------------------------------------------------------
// Code actions
// ----------------------------------------------------------------------------

impl Client {
    /// The fixes that the server offers for some lines of a file, which count from 0: the title of
    /// each, and the text of the file after it.
    #[track_caller]
    fn fixes(&mut self, path: &str, lines: std::ops::RangeInclusive<usize>) -> Vec<(String, String)> {
        let uri = self.uri(path);
        let [start, end] = [lines.start(), lines.end()].map(|line| json!({ "line": line, "character": 0 }));
        let params = json!({
            "textDocument": { "uri": uri },
            "range": { "start": start, "end": end },
            "context": { "diagnostics": [] },
        });
        let answer = self.request("textDocument/codeAction", params);
        let show = |action: &Json| {
            assert_eq!(action["kind"], "quickfix");
            let changes = action["edit"]["changes"].as_object().unwrap();
            assert_eq!(changes.keys().collect::<Vec<_>>(), [&uri]);
            (action["title"].as_str().unwrap().to_string(), edited(&self.texts[path], &changes[&uri]))
        };
        answer.as_array().unwrap().iter().map(show).collect()
    }

    /// Asserts that a fix on `line` gives the parameter `name` the type `t`, and that the finding
    /// is gone after it.
    #[track_caller]
    fn expect_param(&mut self, line: usize, name: &str, t: &str, (from, to): (&str, &str)) {
        let init = self.texts[INIT].clone();
        let title = format!("Fix missing-param-type: `{name}` has no type: the body uses it as `{t}`");
        let fixes = self.fixes(INIT, line..=line);
        let (_, fixed) = fixes.iter().find(|(other, _)| *other == title).unwrap_or_else(|| panic!("{fixes:#?}"));
        assert_eq!(*fixed, init.replacen(from, to, 1));
        self.change(INIT, fixed);
        assert!(!self.fixes(INIT, 0..=99).iter().any(|(other, _)| *other == title), "the finding stays");
        self.change(INIT, &init);
    }
}

#[test]
fn offers_the_fix_of_each_finding_in_the_lines() {
    let init = "\
--- @param name string
return function(name)
  local key = name --[[@as string]]
  return key .. (name --[[@as string]])
end
";
    let mut client = Client::open(&[(INIT, init)]);
    assert_eq!(client.capabilities["codeActionProvider"], json!({ "codeActionKinds": ["quickfix"] }));
    let title = "Fix redundant-cast: the value already has the type `string`".to_string();
    let first = (title.clone(), init.replace("name --[[@as string]]\n", "name\n"));
    let second = (title, init.replace("(name --[[@as string]])", "(name)"));
    assert_eq!(client.fixes(INIT, 1..=1), []);
    let both = [first, second];
    assert_eq!(client.fixes(INIT, 2..=2), both[..1]);
    assert_eq!(client.fixes(INIT, 0..=4), both);
}

#[test]
fn offers_a_fix_of_the_unsaved_text_and_formats_it() {
    let mut client = Client::open(&[(INIT, "return 1\n")]);
    let text = "\
--- @param n integer
return function(n)
  if n > 0 then
    return 'more'
  else
    local word = 'less'
    return word
  end
end
";
    client.change(INIT, text);
    let fixes = client.fixes(INIT, 0..=8);
    let [(title, fixed)] = &fixes[..] else { panic!("{fixes:?}") };
    assert!(title.starts_with("Fix else-after-return: "), "{title}");
    assert_eq!(
        fixed,
        "\
--- @param n integer
return function(n)
  if n > 0 then return 'more' end
  local word = 'less'
  return word
end
"
    );
}

#[test]
fn offers_a_fix_that_depends_on_the_rest_of_the_project() {
    let init = "local M = {}\nfunction M.wait() coroutine.yield() end\nreturn M\n";
    let mut client = Client::open(&[(INIT, init)]);
    let fixes = client.fixes(INIT, 1..=1);
    let [(title, fixed)] = &fixes[..] else { panic!("{fixes:?}") };
    assert!(title.starts_with("Fix missing-async: "), "{title}");
    assert_eq!(*fixed, init.replace("function", "--- @async\nfunction"));
}

#[test]
fn offers_the_type_that_the_body_uses_a_parameter_as() {
    let init = "\
local M = {}
function M.half(n) return n / 2 end
--- Joins two values.
--- @param first string
--- @return string
function M.join(first, second, third) return first .. second .. vim.trim(third) end
function M.word(x)
  if x == 'auto' or x == nil then return 0 end
  return x + 1
end
local list = { function(a) return a + 1 end, function(b) return b + 1 end }
function M.show(value) print(value) end
return { M, list }
";
    let mut client = Client::open(&[(INIT, init)]);
    client.expect_param(1, "n", "number", ("function M.half", "--- @param n number\nfunction M.half"));
    let at_return = "--- @return string";
    client.expect_param(5, "second", "number|string", (at_return, "--- @param second number|string\n--- @return string"));
    client.expect_param(6, "x", "(number|'auto')?", ("function M.word", "--- @param x (number|'auto')?\nfunction M.word"));
    client.expect_param(10, "a", "number", ("local list", "--- @param a number\nlocal list"));
    assert_eq!(client.fixes(INIT, 10..=10).len(), 1, "a comment cannot describe the second function of a line");
    assert_eq!(client.fixes(INIT, 11..=11), []);
}

#[test]
fn offers_no_fix_while_a_file_is_half_written() {
    let other = "lua/demo/other.lua";
    let init = "local n = tostring(1)\nreturn n --[[@as string]]\n";
    let mut client = Client::open(&[(INIT, init), (other, "return 1\n")]);
    client.open_file(other);
    assert_eq!(client.fixes(INIT, 1..=1).len(), 1);
    client.change(other, "return {\n");
    assert_eq!(client.fixes(INIT, 1..=1), []);
    client.change(other, "return {}\n");
    assert_eq!(client.fixes(INIT, 1..=1).len(), 1);
}

#[test]
fn offers_no_fix_in_a_file_that_a_tool_writes() {
    let source = "local n = tostring(1)\nreturn n --[[@as string]]\n";
    let data = "lua/demo/data.lua";
    let script = format!("return [==[{source}]==]\n");
    let mut client = Client::open(&[(INIT, "return 1\n"), ("lua/demo/data.build.lua", &script), (data, source)]);
    client.open_file(data);
    assert_eq!(client.fixes(data, 0..=1), []);
}

// ----------------------------------------------------------------------------
// Rename
// ----------------------------------------------------------------------------

impl Client {
    /// The answer to a rename at the cursor in `marked`, which is a line of `INIT`, or the
    /// message of its error.
    #[track_caller]
    fn try_rename(&mut self, marked: &str, name: &str) -> Result<Json, String> {
        self.try_rename_in(INIT, marked, name)
    }

    #[track_caller]
    fn try_rename_in(&mut self, path: &str, marked: &str, name: &str) -> Result<Json, String> {
        let (line, mut position) = cursor(marked);
        let row = self.texts[path].lines().position(|other| other == line);
        position["line"] = json!(row.unwrap_or_else(|| panic!("no line {line}")));
        let document = json!({ "uri": self.uri(path) });
        self.ask("textDocument/rename", json!({ "textDocument": document, "position": position, "newName": name }))
    }

    /// The text of each file that a rename changes, by its path.
    #[track_caller]
    fn rename(&mut self, marked: &str, name: &str) -> BTreeMap<String, String> {
        let answer = self.try_rename(marked, name).unwrap();
        let root = self.uri("");
        let mut out = BTreeMap::new();
        for (uri, edits) in answer["changes"].as_object().unwrap() {
            let path = uri.strip_prefix(&root).unwrap().to_string();
            let text = self.texts.get(&path).cloned().unwrap_or_else(|| self.project.read(&path));
            out.insert(path, edited(&text, edits));
        }
        out
    }

    /// A rename changes only `INIT`, whose text it makes `wanted`.
    #[track_caller]
    fn renames(&mut self, marked: &str, name: &str, wanted: &str) {
        let changed = self.rename(marked, name);
        assert_eq!(changed.keys().collect::<Vec<_>>(), [INIT], "{marked}");
        assert_eq!(changed[INIT], wanted, "{marked}");
    }

    #[track_caller]
    fn refuses(&mut self, marked: &str, name: &str, message: &str) {
        let error = self.try_rename(marked, name).expect_err(marked);
        contains(&error, message);
    }
}

#[test]
fn renames_a_variable_where_it_is_in_scope_and_in_its_annotations() {
    let source = "\
local size = 1
--- @param size integer the 𝄞 size
--- @param other string?
local function grow(size, other)
  --- @cast other string
  local unknown = 1
  print('𝄞', size, other, ({ size = size }).size)
  return size
end
return grow(size)
";
    let mut client = Client::open(&[(INIT, source)]);
    let parameter = "\
local size = 1
--- @param width integer the 𝄞 size
--- @param other string?
local function grow(width, other)
  --- @cast other string
  local unknown = 1
  print('𝄞', width, other, ({ size = width }).size)
  return width
end
return grow(size)
";
    client.renames("  return si|ze", "width", parameter);
    client.renames("local function grow(si|ze, other)", "width", parameter);
    let outer = source.replacen("local size", "local width", 1).replace("grow(size)\n", "grow(width)\n");
    client.renames("return grow(si|ze)", "width", &outer);
    let other = source.replace("other", "label");
    client.renames("local function grow(size, oth|er)", "label", &other);
}

#[test]
fn renames_a_global_in_every_file() {
    let other = "lua/demo/other.lua";
    let mut client = Client::open(&[
        (INIT, "made = 1\nprint(made)\nreturn 1\n"),
        (other, "local function f(made) return made end\nreturn f(made)\n"),
    ]);
    let changed = client.rename("print(ma|de)", "built");
    assert_eq!(changed[INIT], "built = 1\nprint(built)\nreturn 1\n");
    assert_eq!(changed[other], "local function f(made) return made end\nreturn f(built)\n");
}

#[test]
fn renames_a_field_in_every_file_and_in_the_class_that_declares_it() {
    let boxes = "\
--- @class demo.Box
--- @field size integer the size of a box
--- @field name string
local Box = {}
function Box:grow() self.size = self.size + 1 end
return Box
";
    let init = "\
local M = { size = 'a table of its own' }
--- @param box demo.Box
function M.show(box) return box.size, box.name, M.size end
M.show({ size = 1, name = 'a', grow = print })
return M
";
    let uses = "\
local demo = require 'demo'
--- @type demo.Box
local box = { size = 2, name = 'b', grow = print }
demo.show(box)
return box.size + #demo.size
";
    let mut client =
        Client::open(&[(INIT, init), ("lua/demo/box.lua", boxes), ("lua/demo/uses.lua", uses)]);
    let changed = client.rename("function M.show(box) return box.si|ze, box.name, M.size end", "width");
    assert_eq!(
        changed["lua/demo/box.lua"],
        boxes.replace("@field size", "@field width").replace("self.size", "self.width")
    );
    assert_eq!(changed[INIT], init.replace("box.size", "box.width").replace("{ size = 1", "{ width = 1"));
    assert_eq!(changed["lua/demo/uses.lua"], uses.replace("{ size = 2", "{ width = 2").replace("box.size", "box.width"));

    let changed = client.rename("function M.sh|ow(box) return box.size, box.name, M.size end", "draw");
    assert_eq!(changed[INIT], init.replace("show", "draw"));
    assert_eq!(changed["lua/demo/uses.lua"], uses.replace("show", "draw"));
    assert_eq!(changed.len(), 2);
}

#[test]
fn renames_a_field_from_the_comment_that_declares_it() {
    let source = "\
--- @class demo.Token
--- @field field string
--- @field private secret string
--- @field [\"quoted\"] string
local Token = {}
function Token:text() return self.field .. self.secret .. self.quoted end
return Token
";
    let mut client = Client::open(&[(INIT, source)]);
    let wanted = source.replace("@field field", "@field name").replace("self.field", "self.name");
    client.renames("--- @field fi|eld string", "name", &wanted);
    client.renames("--- @field private sec|ret string", "key", &source.replace("secret", "key"));
    let quoted = "function Token:text() return self.field .. self.secret .. self.quo|ted end";
    client.renames(quoted, "text_of", &source.replace("quoted", "text_of"));
}

/// Otherwise, a call through the parent would no longer find the method of the child.
#[test]
fn renames_a_method_together_with_the_one_that_it_overrides() {
    let source = "\
--- @class demo.Animal
local Animal = {}
function Animal:speak() return 'none' end
--- @class demo.Dog: demo.Animal
local Dog = {}
function Dog:speak() return 'wuff' end
--- @param animal demo.Animal
--- @param dog demo.Dog
return function(animal, dog) return animal:speak(), dog:speak() end
";
    let mut client = Client::open(&[(INIT, source)]);
    let wanted = source.replace("speak", "talk");
    client.renames("function Animal:spe|ak() return 'none' end", "talk", &wanted);
    client.renames("function Dog:spe|ak() return 'wuff' end", "talk", &wanted);
}

#[test]
fn refuses_a_rename_that_would_change_what_the_code_does() {
    let source = "\
local size, width = 1, 2
local box = { size = size, width = width }
print(size, box.size, string.rep('a', 2))
local function f(unknown) return unknown.size end
local T = {}
function T:get() return self end
goto done
::done::
return { f, T }
";
    let mut client = Client::open(&[(INIT, source)]);
    let local = "local si|ze, width = 1, 2";
    client.refuses(local, "width", "`width`");
    client.refuses(local, "print", "`print`");
    client.refuses(local, "end", "`end` is not a name");
    client.refuses(local, "a b", "`a b` is not a name");
    client.refuses("print(size, box.si|ze, string.rep('a', 2))", "width", "`width`");
    client.refuses("pri|nt(size, box.size, string.rep('a', 2))", "show", "cannot rename `print`: <std> defines it, and it is not in the project");
    client.refuses("print(size, box.size, string.re|p('a', 2))", "times", "cannot rename `rep`: <std> defines it, and it is not in the project");
    client.refuses("local function f(unknown) return unknown.si|ze end", "width", "nothing tells where it is defined");
    client.refuses("function T:get() return se|lf end", "this", "`self`");
    client.refuses("go|to done", "x", "no variable or field");
}

#[test]
fn refuses_to_rename_what_a_vendored_file_or_a_build_script_defines() {
    let mut client = Client::open(&[
        (INIT, "local dep, data = require 'demo.vendor.dep', require 'demo.data'\nreturn dep.run + data.answer\n"),
        ("lua/demo/vendor/dep.lua", "return { run = 1 }\n"),
        ("lua/demo/data.build.lua", "return { answer = 42 }\n"),
        ("lua/demo/data.lua", "return { answer = 42 }\n"),
    ]);
    client.refuses(
        "return dep.r|un + data.answer",
        "go",
        "cannot rename `run`: lua/demo/vendor/dep.lua defines it, and `nvl install` writes that file",
    );
    client.refuses(
        "return dep.run + data.ans|wer",
        "go",
        "cannot rename `answer`: lua/demo/data.lua defines it, and `nvl build` writes that file",
    );
}

#[test]
fn renames_a_field_in_a_string_key_and_in_a_cast() {
    let source = "\
--- @class demo.Box
--- @field size integer?
--- @field lid demo.Lid
--- @class demo.Lid
--- @field size integer?
--- @param box demo.Box
--- @param lid demo.Lid
return function(box, lid)
  --- @cast box.size integer
  print(box.size + 1, box['size'], box[\"size\"])
  --- @cast box.lid.size integer
  print(box.lid.size + 1)
  --- @cast lid.size integer
  print(lid.size + 1)
  --- @type demo.Box
  local made = { ['size'] = 1, lid = lid }
  return made
end
";
    let mut client = Client::open(&[(INIT, source)]);
    let of_box = "\
--- @class demo.Box
--- @field width integer?
--- @field lid demo.Lid
--- @class demo.Lid
--- @field size integer?
--- @param box demo.Box
--- @param lid demo.Lid
return function(box, lid)
  --- @cast box.width integer
  print(box.width + 1, box['width'], box[\"width\"])
  --- @cast box.lid.size integer
  print(box.lid.size + 1)
  --- @cast lid.size integer
  print(lid.size + 1)
  --- @type demo.Box
  local made = { ['width'] = 1, lid = lid }
  return made
end
";
    client.renames("  print(box.si|ze + 1, box['size'], box[\"size\"])", "width", of_box);
    let of_lid = "\
--- @class demo.Box
--- @field size integer?
--- @field lid demo.Lid
--- @class demo.Lid
--- @field width integer?
--- @param box demo.Box
--- @param lid demo.Lid
return function(box, lid)
  --- @cast box.size integer
  print(box.size + 1, box['size'], box[\"size\"])
  --- @cast box.lid.width integer
  print(box.lid.width + 1)
  --- @cast lid.width integer
  print(lid.width + 1)
  --- @type demo.Box
  local made = { ['size'] = 1, lid = lid }
  return made
end
";
    client.renames("  print(lid.si|ze + 1)", "width", of_lid);
}

#[test]
fn refuses_to_rename_a_field_that_only_a_table_type_in_a_comment_has() {
    let source = "--- @param spot { row: integer }\nreturn function(spot) return spot.row end\n";
    let mut client = Client::open(&[(INIT, source)]);
    client.refuses("return function(spot) return spot.r|ow end", "line", "nothing tells where it is defined");
}

#[test]
fn renames_a_type_in_every_annotation() {
    let source = "\
--- @class demo.Box<T>: demo.Base
--- @field inner? demo.Box<T>
local Box = {}

--- @alias demo.Boxes demo.Box<string>[]|table<string, demo.Boxes>

--- @type demo.Boxes?
local all

--- @enum demo.Color
local COLORS = { red = 1, all = all }

--- @generic T: demo.Base
--- @param box demo.Box<T> a demo.Box
--- @param on_done fun(box: demo.Box<T>, color: demo.Color): demo.BoxLike
function Box.open(box, on_done)
  --- @cast box demo.Box<T>
  on_done(box --[[@as demo.Box<T>]], COLORS.red)
end
return Box
";
    let base = "--- @class demo.Base\n--- @class demo.BoxLike\n--- @type demo.Box<string>?\nreturn nil\n";
    let other = "lua/demo/base.lua";
    let mut client = Client::open(&[(INIT, source), (other, base)]);
    let of_box = |text: &str| {
        let text = text.replace("demo.Box<", "demo.Crate<");
        text.replace("a demo.Crate", "a demo.Box")
    };
    let expected = BTreeMap::from([(INIT.to_string(), of_box(source)), (other.to_string(), of_box(base))]);
    assert_eq!(client.rename("--- @class demo.B|ox<T>: demo.Base", "demo.Crate"), expected);
    assert_eq!(client.rename("  --- @cast box demo.Bo|x<T>", "demo.Crate"), expected);
    client.renames("--- @enum de|mo.Color", "demo.Paint", &source.replace("demo.Color", "demo.Paint"));
    client.renames("--- @type demo.Bo|xes?", "demo.All", &source.replace("demo.Boxes", "demo.All"));
}

#[test]
fn refuses_to_rename_a_type_to_a_name_that_means_something_else() {
    let source = "\
--- @class demo.Box<T>
--- @field item T
--- @class demo.Lid
--- @type demo.Box<vim.Pos>?, demo.Missing
local a, b
return { a, b }
";
    let mut client = Client::open(&[(INIT, source)]);
    let class = "--- @class demo.B|ox<T>";
    client.refuses(class, "demo.Lid", "there already is a type `demo.Lid`");
    client.refuses(class, "string", "there already is a type `string`");
    client.refuses(class, "T", "`T` is a type parameter in lua/demo/init.lua");
    client.refuses(class, "demo Box", "`demo Box` is not the name of a type");
    client.refuses("--- @field item |T", "U", "cannot rename the type parameter `T`");
    client.refuses("--- @type demo.Box<vim.P|os>?, demo.Missing", "Pos", "cannot rename `vim.Pos`");
    client.refuses("--- @type demo.Box<vim.Pos>?, demo.Mis|sing", "Pos", "nothing tells where it is defined");
}

/// A check skips hidden files, but a person writes them too.
#[test]
fn renames_in_a_hidden_file() {
    let hidden = ".nvim.lua";
    let mut client = Client::open(&[
        (INIT, "--- @class demo.Box\n--- @field size integer\n"),
        (hidden, "local root = 1\nlocal box = { size = root } --- @type demo.Box\nreturn box.size\n"),
    ]);
    client.open_file(hidden);
    let answer = client.try_rename_in(hidden, "local ro|ot = 1", "folder").unwrap();
    assert_eq!(answer["changes"][client.uri(hidden)].as_array().unwrap().len(), 2);
    let answer = client.try_rename_in(hidden, "return box.si|ze", "width").unwrap();
    assert_eq!(answer["changes"][client.uri(hidden)].as_array().unwrap().len(), 2);
    assert_eq!(answer["changes"][client.uri(INIT)].as_array().unwrap().len(), 1);
}

#[test]
fn says_what_a_rename_is_about_before_the_new_name_is_known() {
    let mut client = Client::open(&[(INIT, "local s = '𝄞' local size = 1\nprint(s, size)\n")]);
    let answer = client.ask_line("textDocument/prepareRename", "local s = '𝄞' local si|ze = 1");
    assert_eq!(answer, json!({ "start": { "line": 0, "character": 21 }, "end": { "line": 0, "character": 25 } }));
}

// ----------------------------------------------------------------------------
// Formatting
// ----------------------------------------------------------------------------

impl Client {
    #[track_caller]
    fn format(&mut self, path: &str) -> Result<Json, String> {
        let options = json!({ "tabSize": 8, "insertSpaces": false });
        let params = json!({ "textDocument": { "uri": self.uri(path) }, "options": options });
        self.ask("textDocument/formatting", params)
    }
}

#[test]
fn formats_the_unsaved_text_as_nvl_fmt_does() {
    let mut client = Client::open(&[(INIT, "return 1\n")]);
    let source = "local a = '𝄞'\nlocal   b=\"x\"\n\n\nif a then\nprint( b )\nend\nreturn a\n";
    client.change(INIT, source);
    let edits = client.format(INIT).unwrap();
    let printed = "local a = '𝄞'\nlocal b = 'x'\n\nif a then print(b) end\nreturn a\n";
    assert_eq!(edited(source, &edits), printed);
    // The lines around the change stay, and so do the marks that an editor has on them.
    assert_eq!(
        edits[0]["range"],
        json!({ "start": { "line": 1, "character": 0 }, "end": { "line": 7, "character": 0 } })
    );
    client.change(INIT, printed);
    assert_eq!(client.format(INIT).unwrap(), json!([]));
}

#[test]
fn formats_no_file_that_a_tool_writes_nor_one_with_a_syntax_error() {
    let vendored = "lua/demo/vendor/dep.lua";
    let mut client = Client::open(&[(INIT, "return   1\n"), (vendored, "return   1\n")]);
    client.open_file(vendored);
    assert_eq!(client.format(vendored).unwrap(), json!([]));
    client.change(INIT, "return (\n");
    let error = client.format(INIT).unwrap_err();
    contains(&error, "lua/demo/init.lua:2:1");
}

// ----------------------------------------------------------------------------
// Symbols
// ----------------------------------------------------------------------------

/// Each symbol on a line of its own, below the one that holds it, with the text that its name
/// has in the source.
fn outline(text: &str, symbols: &Json, depth: usize, out: &mut String) {
    let kinds = HashMap::from([
        (5, "class"),
        (6, "method"),
        (8, "field"),
        (10, "enum"),
        (11, "alias"),
        (12, "function"),
        (13, "variable"),
    ]);
    let part = |range: &Json| {
        let line = text.lines().nth(range["start"]["line"].as_u64().unwrap() as usize).unwrap();
        assert_eq!(range["start"]["line"], range["end"]["line"]);
        line[byte_at(line, &range["start"]["character"])..byte_at(line, &range["end"]["character"])].to_string()
    };
    for symbol in symbols.as_array().unwrap() {
        let (range, selected) = (&symbol["range"], &symbol["selectionRange"]);
        let place = |place: &Json| (place["line"].as_u64(), place["character"].as_u64());
        assert!(place(&range["start"]) <= place(&selected["start"]) && place(&selected["end"]) <= place(&range["end"]));
        let kind = kinds[&symbol["kind"].as_u64().unwrap()];
        let lines = format!("{}-{}", range["start"]["line"], range["end"]["line"]);
        let name = symbol["name"].as_str().unwrap();
        *out += &format!("{}{kind} {name} [{}] {lines}\n", "  ".repeat(depth), part(selected));
        outline(text, &symbol["children"], depth + 1, out);
    }
}

#[test]
fn lists_the_symbols_of_a_file() {
    let source = "\
--- @class demo.Box: demo.Base a box
--- @field size integer
--- @field private near? string
local Box, count = {}, 1

--- @alias demo.Mode 'on'|'off'

--- @enum demo.Color
local COLORS = { red = 1, paint = function() end }

local function grow(size)
  local wide = size
  local function twice() return wide * 2 end
  return twice
end

function Box:show()
  vim.schedule(function()
    local later = function() end
    later()
  end)
end

Box.VERSION = '1'
Box.make = function() return grow end
function Box.nested.run() end
describe('box', function() local function helper() end helper() end)
return Box
";
    let mut client = Client::open(&[(INIT, source)]);
    let params = json!({ "textDocument": { "uri": client.uri(INIT) } });
    let symbols = client.request("textDocument/documentSymbol", params);
    let mut out = String::new();
    outline(source, &symbols, 0, &mut out);
    assert_eq!(
        out,
        "\
class demo.Box [demo.Box] 0-2
  field size [size] 1-1
  field near [near] 2-2
variable Box [Box] 3-3
variable count [count] 3-3
alias demo.Mode [demo.Mode] 5-5
enum demo.Color [demo.Color] 7-7
variable COLORS [COLORS] 8-8
  function paint [paint] 8-8
function grow [grow] 10-14
  function twice [twice] 12-12
method Box:show [show] 16-21
  function later [later] 18-18
field Box.VERSION [VERSION] 23-23
function Box.make [make] 24-24
function Box.nested.run [run] 25-25
function helper [helper] 26-26
"
    );
}

// ----------------------------------------------------------------------------
// Semantic tokens
// ----------------------------------------------------------------------------

impl Client {
    /// The tokens of the text, one line for each line that has some, as `text:type`.
    fn tokens(&mut self, text: &str) -> String {
        self.change(INIT, text);
        let types = self.capabilities["semanticTokensProvider"]["legend"]["tokenTypes"].clone();
        let params = json!({ "textDocument": { "uri": self.uri(INIT) } });
        let answer = self.request("textDocument/semanticTokens/full", params);
        let data: Vec<usize> = serde_json::from_value(answer["data"].clone()).unwrap();
        let lines: Vec<Vec<u16>> = text.split('\n').map(|line| line.encode_utf16().collect()).collect();
        let (mut out, mut line, mut start) = (String::new(), 0, 0);
        for token in data.chunks(5) {
            let &[lines_on, units_on, length, kind, modifiers] = token else { panic!("{token:?} is no token") };
            assert_eq!(modifiers, 0);
            if lines_on > 0 {
                (line, start) = (line + lines_on, 0);
            }
            if !out.is_empty() {
                out.push(if lines_on > 0 { '\n' } else { ' ' });
            }
            start += units_on;
            let text = String::from_utf16(&lines[line][start..start + length]).unwrap();
            out.push_str(&format!("{text}:{}", types[kind].as_str().unwrap()));
        }
        out
    }
}

#[test]
fn tells_the_type_of_each_token_also_in_the_extended_syntax() {
    let mut client = Client::open(&[(INIT, "")]);
    let mut are = |code: &str, wanted: &str| assert_eq!(client.tokens(code), wanted, "{code}");
    are(
        "const a = b?.c ?? 0b1\n",
        "const:keyword a:variable =:operator b:variable ?.:operator c:property ??:operator 0b1:number",
    );
    are(
        "while x do continue end\n",
        "while:keyword x:variable do:keyword continue:keyword end:keyword",
    );
    // Without their meaning as a statement, the two words are names.
    are("continue = const\n", "continue:variable =:operator const:variable");
    are(
        "local f = |a| -> a * 2\n",
        "local:keyword f:function =:operator |:operator a:parameter |:operator ->:operator a:parameter \
         *:operator 2:number",
    );
    are(
        "x += y != 1 ? 'a' : z\n",
        "x:variable +=:operator y:variable !=:operator 1:number ?:operator ::operator z:variable",
    );
    are(
        "if a || !b and not c then end\n",
        "if:keyword a:variable ||:operator !:operator b:variable and:keyword not:keyword c:variable \
         then:keyword end:keyword",
    );
    are(
        "function M.go(self, n, ...)\n  return n, self, M\nend\n",
        "function:keyword M:variable go:function self:parameter n:parameter\n\
         return:keyword n:parameter self:parameter M:variable\nend:keyword",
    );
    are(
        "function M:go() end\nm:go()\nm.a.go 'x'\ngo {}\n",
        "function:keyword M:variable go:method end:keyword\nm:variable go:method\n\
         m:variable a:property go:function\ngo:function",
    );
    are(
        "local t = { a = 1, b = function() end, ['c'] = true, d }\n",
        "local:keyword t:variable =:operator a:property =:operator 1:number b:function =:operator \
         function:keyword end:keyword =:operator d:variable",
    );
    are(
        "local function go() end\nM.x, M.y = go, function() end\n",
        "local:keyword function:keyword go:function end:keyword\n\
         M:variable x:property M:variable y:function =:operator go:variable function:keyword end:keyword",
    );
    are("goto done\n::done::\n", "goto:keyword");
}

#[test]
fn tells_the_tokens_of_a_text_that_is_not_complete_in_utf_16_units() {
    let mut client = Client::open(&[(INIT, "")]);
    let text = "local a = '😀' .. b\n-- a comment\nlocal c = a.\n";
    let wanted = "local:keyword a:variable =:operator ..:operator b:variable\n\
                  local:keyword c:variable =:operator a:variable";
    assert_eq!(client.tokens(text), wanted);
    assert_eq!(client.tokens(""), "");
}

#[test]
fn tells_the_tokens_of_the_annotations_and_none_in_their_descriptions() {
    let mut client = Client::open(&[(INIT, "")]);
    let mut are = |code: &str, wanted: &str| assert_eq!(client.tokens(code), wanted, "{code}");
    are(
        "--- Reads a string.\n--- @param box? my.Box|nil the integer box\n--- @return string the text\n",
        "@param:keyword box:parameter ?:operator my.Box:type |:operator nil:type\n@return:keyword string:type",
    );
    are(
        "--- @class (exact) my.Box<T: table>: my.Base, { x: 1 }\n--- @field private name? T[]\n\
         --- @field ['a b'] table<string, `T`>\n--- @operator add(integer): my.Box\n",
        "@class:keyword exact:keyword my.Box:type T:type table:type my.Base:type x:property 1:number\n\
         @field:keyword private:keyword name:property ?:operator T:type\n\
         @field:keyword 'a b':string table:type string:type `T`:type\n\
         @operator:keyword add:function integer:type my.Box:type",
    );
    are(
        "--- @alias Mode\n--- | 'on' # the integer\n--- | false\n",
        "@alias:keyword Mode:type\n|:operator 'on':string\n|:operator false:type",
    );
    are(
        "--- @type async fun<K>(key: keyof K, ...: string?): (ok: boolean, why: string)\n",
        "@type:keyword async:keyword fun:keyword K:type key:parameter keyof:keyword K:type string:type \
         ?:operator ok:variable boolean:type why:variable string:type",
    );
    are("--- @type fun(): (string)\n", "@type:keyword fun:keyword string:type");
    // A type can go on in the next line.
    are(
        "--- @type {\n---   [string]: integer,\n---   name: T }\n",
        "@type:keyword\nstring:type integer:type\nname:property T:type",
    );
    are("--- @type { [K in keyof T]: K }\n", "@type:keyword K:type in:keyword keyof:keyword T:type K:type");
    are(
        "--- @cast x.y +string, -?\nprint(x --[[@as my.Box]])\n",
        "@cast:keyword x.y:variable +:operator string:type -?:operator\n\
         print:function x:variable @as:keyword my.Box:type",
    );
    are("-- @param x string\nlocal s = '--- @type string'\n", "local:keyword s:variable =:operator");
}

const ANNOTATED: &str = "\
--- A box of things.
--- @class demo.Box<T: table>
--- @field name? string
--- @field items T[]

--- How fast.
--- @alias demo.Mode 'slow'|'fast'

--- @generic K: table
--- @param box? demo.Box<K> the box
--- @param mode demo.Mode
--- @param each fun(box: integer): missing.Type
--- @return integer count
--- @nodiscard
local function read(box, mode, each) return 1, box, mode, each end
return read
";

#[test]
fn shows_what_the_names_in_an_annotation_mean() {
    let mut client = Client::open(&[(INIT, ANNOTATED)]);
    let class = |of: &str| format!("demo.Box<{of}> {{\n  items: {of}[],\n  name?: string,\n}}");
    let mut is = |marked: &str, code: &str, text: &str| {
        let text = if text.is_empty() { String::new() } else { format!("\n\n{text}") };
        assert_eq!(client.hover(marked), Some(lua_block(code) + &text), "{marked}");
    };
    is("--- @class demo.B|ox<T: table>", &class("T"), "A box of things.");
    is("--- @param box? demo|.Box<K> the box", &class("K"), "A box of things.");
    is("--- @param box? demo.Box<|K> the box", "K: table", "");
    is("--- @param b|ox? demo.Box<K> the box", "box: demo.Box<K>?", "");
    is("--- @field na|me? string", "name: string?", "");
    is("--- @field items |T[]", "T: table", "");
    is("--- @param mode demo.Mo|de", "demo.Mode = 'slow'|'fast'", "How fast.");
    is("--- @alias demo.M|ode 'slow'|'fast'", "demo.Mode = 'slow'|'fast'", "How fast.");
    is("--- @return inte|ger count", "integer", "");
    for marked in [
        "--- @param box? demo.Box<K> the b|ox",
        "--- @param each fun(box: integer): miss|ing.Type",
        "--- How f|ast.",
    ] {
        assert_eq!(client.hover(marked), None, "{marked}");
    }
}

#[test]
fn shows_the_type_of_each_name_that_an_annotation_describes() {
    let source = "\
--- @param box { size?: integer, near: demo.Near }
--- @param each fun(first?: string, rest): (ok: boolean)
--- @writes box
--- @return_cast each function
local function read(box, each) box.size = 1 return each end

--- @param value string|integer|nil
local function show(value)
  print(value)
  --- @cast value -nil
  print(value)
end

--- @class demo.Near
return { read = read, show = show }
";
    let mut client = Client::open(&[(INIT, source)]);
    let shape = "box: {\n  near: demo.Near,\n  size?: integer,\n}";
    for (marked, code) in [
        ("--- @param box { si|ze?: integer, near: demo.Near }", "size: integer?"),
        ("--- @param box { size?: integer, ne|ar: demo.Near }", "near: demo.Near"),
        ("--- @param each fun(fi|rst?: string, rest): (ok: boolean)", "first: string?"),
        ("--- @param each fun(first?: string, rest): (o|k: boolean)", "ok: boolean"),
        ("--- @writes b|ox", shape),
        ("--- @param b|ox { size?: integer, near: demo.Near }", shape),
        ("--- @return_cast ea|ch function", "each: function"),
        ("  --- @cast va|lue -nil", "value: integer|string"),
    ] {
        client.hovers(marked, code);
    }
    assert_eq!(client.hover("--- @param each fun(first?: string, re|st): (ok: boolean)"), None);
}

#[test]
fn shows_what_a_tag_means() {
    let mut client = Client::open(&[(INIT, ANNOTATED)]);
    let wanted = lua_block("@nodiscard") + "\n\nA call has to use what the function returns.";
    assert_eq!(client.hover("--- @nodis|card"), Some(wanted.clone()));
    assert_eq!(client.hover("--- |@nodiscard"), Some(wanted));
    contains(&client.hover("--- @pa|ram mode demo.Mode").unwrap(), "@param <name>[?] <type>");
}

#[test]
fn warns_about_a_dependency_that_is_not_installed() {
    let project = Project::neovim(&[(INIT, "return {}\n")]);
    project.write("nvelope.json", r#"{ "name": "myplug", "dependencies": { "dep": "me/dep.nvim@v1" } }"#);
    let mut client = Client::open_project(project);
    assert_eq!(client.message(), json!({ "type": 2, "message": "nvl: not installed: dep; run `nvl install`" }));
}

#[test]
fn a_save_builds_the_modules_of_the_build_scripts() {
    let script = "lua/demo/words.build.lua";
    let source = "print(require('demo.words').b)\n";
    let mut client = Client::open(&[(script, "return { a = 'a' }\n"), ("lua/demo/words.lua", "return { a = 'a' }\n"), (INIT, source)]);
    client.waits_until_shown(&["0:6-0:29 ERROR undefined-field"]);
    client.save(script, "return { b = 'b' }\n");
    client.waits_until_shown(&[]);
    contains(&client.project.read("lua/demo/words.lua"), "b = 'b'");
}

#[test]
fn a_build_script_that_fails_on_a_save_is_told_once_until_it_fails_in_another_way() {
    let script = "lua/demo/words.build.lua";
    let mut client = Client::open(&[(INIT, "return {}\n")]);
    for (source, error) in [("error 'first'\n", "first"), ("error 'second'\n", "second")] {
        client.save(script, source);
        contains(client.message()["message"].as_str().unwrap(), error);
        client.save(INIT, "return {}\n");
    }
}
