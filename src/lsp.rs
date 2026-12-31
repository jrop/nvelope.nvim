//! `nvl lsp`: a language server on stdin and stdout. It keeps the text of the open files, and
//! one checker that answers every question about them. A check of the whole project goes file
//! by file, and the server reads its messages in between.
use crate::check::{
    Checker, Code, Completion, CompletionKind, Finding, Keeper, Level, Origin, Report, SignatureHelp, Symbol,
    SymbolKind, TypedToken, fixed,
};
use crate::types::syntax::TokenType;
use crate::{Error, Result, build, deps, files, nvim};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, Write};
use std::ops::Range;
use std::path::Path;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

/// How long nobody has to type before the server checks the new text.
const PAUSE: Duration = Duration::from_millis(200);

const METHOD_NOT_FOUND: i32 = -32601;
const REQUEST_FAILED: i32 = -32803;

/// A request when it has an `id`, else a notification.
#[derive(Deserialize)]
struct Message {
    id: Option<Value>,
    method: Option<String>,
    #[serde(default)]
    params: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct InitializeParams {
    root_uri: Option<String>,
    workspace_folders: Option<Vec<Folder>>,
}

#[derive(Deserialize)]
struct Folder {
    uri: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DocumentParams {
    text_document: Document,
    position: Option<Position>,
    #[serde(default)]
    content_changes: Vec<Change>,
}

#[derive(Deserialize)]
struct ReferenceParams {
    context: ReferenceContext,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReferenceContext {
    include_declaration: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CodeActionParams {
    text_document: Document,
    range: Range<Position>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RenameParams {
    new_name: String,
}

#[derive(Deserialize)]
struct Document {
    uri: String,
    text: Option<String>,
}

/// The whole new text.
#[derive(Deserialize)]
struct Change {
    text: String,
}

/// A place as LSP counts it: from 0, and in UTF-16 units.
#[derive(Clone, Copy, Deserialize, Serialize)]
struct Position {
    line: u32,
    character: u32,
}

// Text

fn utf16_len(text: &[u8]) -> u32 {
    String::from_utf8_lossy(text).encode_utf16().count() as u32
}

fn lines_of(text: &[u8]) -> Vec<&[u8]> {
    text.split(|byte| *byte == b'\n').collect()
}

/// The place after `column` bytes of a line, which counts from 1.
fn position(lines: &[&[u8]], line: u32, column: usize) -> Position {
    let text = lines.get(line as usize - 1).copied().unwrap_or_default();
    Position { line: line - 1, character: utf16_len(&text[..column.min(text.len())]) }
}

/// The places where some bytes of a text start and end.
fn range_of(lines: &[&[u8]], bytes: Range<usize>) -> Value {
    let place = |at: usize| {
        let mut left = at;
        let line = lines.iter().position(|line| {
            let is_here = left <= line.len();
            left -= if is_here { 0 } else { line.len() + 1 };
            is_here
        });
        position(lines, line.expect("the byte is in the text") as u32 + 1, left)
    };
    json!({ "start": place(bytes.start), "end": place(bytes.end) })
}

/// The lines that differ between two texts, from the first to the last one: their bytes in
/// each text.
fn changed_lines(old: &[u8], new: &[u8]) -> (Range<usize>, Range<usize>) {
    let same = std::iter::zip(old, new).take_while(|(a, b)| a == b).count();
    let start = old[..same].iter().rposition(|byte| *byte == b'\n').map_or(0, |end| end + 1);
    let rests = std::iter::zip(old[start..].iter().rev(), new[start..].iter().rev());
    let same = rests.take_while(|(a, b)| a == b).count();
    let tail = &old[old.len() - same..];
    let kept = tail.iter().position(|byte| *byte == b'\n').map_or(0, |end| tail.len() - end - 1);
    (start..old.len() - kept, start..new.len() - kept)
}

/// The edits that turn the text of a file into another one.
fn text_edits(old: &[u8], new: &[u8]) -> Value {
    if new == old {
        return json!([]);
    }
    let (before, after) = changed_lines(old, new);
    json!([{ "range": range_of(&lines_of(old), before), "newText": String::from_utf8_lossy(&new[after]) }])
}

/// The byte at a place, or at the end of its line when the line is shorter.
fn byte_at(text: &str, place: Position) -> usize {
    let mut start = 0;
    for _ in 0..place.line {
        start = text[start..].find('\n').map_or(text.len(), |length| start + length + 1);
    }
    let line = text[start..].split('\n').next().unwrap_or_default();
    let mut units = 0;
    let before = line.chars().take_while(|char| {
        units += char.len_utf16() as u32;
        units <= place.character
    });
    start + before.map(char::len_utf8).sum::<usize>()
}

fn path_from_uri(uri: &str) -> String {
    let encoded = uri.strip_prefix("file://").unwrap_or(uri).as_bytes();
    let mut path = Vec::new();
    let mut at = 0;
    while at < encoded.len() {
        let code = encoded.get(at + 1..at + 3).filter(|_| encoded[at] == b'%');
        let byte = code.and_then(|code| u8::from_str_radix(std::str::from_utf8(code).ok()?, 16).ok());
        path.push(byte.unwrap_or(encoded[at]));
        at += if byte.is_some() { 3 } else { 1 };
    }
    let path = String::from_utf8_lossy(&path).replace('\\', "/");
    // On Windows, a slash comes before the drive, as in `file:///C:/code`.
    let has_drive = path.as_bytes().get(2) == Some(&b':');
    let path = if has_drive { &path[1..] } else { &path };
    path.trim_end_matches('/').to_string()
}

fn uri_from_path(path: &str) -> String {
    let mut uri = String::from(if path.starts_with('/') { "file://" } else { "file:///" });
    for byte in path.bytes() {
        match byte {
            byte if byte.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@/".contains(&byte) => uri.push(byte as char),
            byte => uri += &format!("%{byte:02X}"),
        }
    }
    uri
}

// Messages

fn send(mut message: Value) {
    message["jsonrpc"] = "2.0".into();
    let body = message.to_string();
    let mut out = std::io::stdout().lock();
    // A client that is gone also closes stdin, which ends the server.
    let _ = write!(out, "Content-Length: {}\r\n\r\n{body}", body.len()).and_then(|()| out.flush());
}

fn notify(method: &str, params: Value) {
    send(json!({ "method": method, "params": params }));
}

/// Tells the user about a problem that belongs to no file.
fn warn(problem: &str) {
    const WARNING: u8 = 2;
    notify("window/showMessage", json!({ "type": WARNING, "message": format!("nvl: {problem}") }));
}

/// The next whole message, or None at the end of the input.
fn read_message(input: &mut impl BufRead) -> Option<Vec<u8>> {
    let mut length = None;
    loop {
        let mut line = String::new();
        if input.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().ok();
        }
    }
    let mut body = vec![0; length?];
    input.read_exact(&mut body).ok()?;
    Some(body)
}

/// Passes on each message that arrives on stdin, until the client leaves.
fn listen(messages: &Sender<Message>) {
    let mut input = std::io::stdin().lock();
    while let Some(body) = read_message(&mut input) {
        match serde_json::from_slice(&body) {
            Ok(message) => {
                if messages.send(message).is_err() {
                    return;
                }
            }
            Err(error) => eprintln!("nvl: cannot read the message: {error}"),
        }
    }
}

fn read_params<T: for<'a> Deserialize<'a>>(params: Value) -> Result<T> {
    serde_json::from_value(params).map_err(|error| Error(format!("params: {error}")))
}

// Answers

fn markdown(text: &str) -> Option<Value> {
    (!text.is_empty()).then(|| json!({ "kind": "markdown", "value": text }))
}

fn diagnostic(finding: &Finding, level: Level, lines: &[&[u8]]) -> Value {
    const ERROR: u32 = 1;
    const WARNING: u32 = 2;
    let span = finding.span;
    // What goes on below its first line would underline a whole function.
    let end = if span.end_line == span.line { span.end_column as usize - 1 } else { usize::MAX };
    json!({
        "range": {
            "start": position(lines, span.line, span.column as usize - 1),
            "end": position(lines, span.line, end),
        },
        "severity": if level == Level::Warning { WARNING } else { ERROR },
        "code": finding.code.name(),
        "source": "nvl",
        "message": finding.message,
    })
}

fn completion_item(found: &Completion, place: usize, range: Option<&Value>) -> Value {
    // The numbers of `CompletionItemKind`.
    let kind = match found.kind {
        CompletionKind::Method => 2,
        CompletionKind::Function => 3,
        CompletionKind::Field => 5,
        CompletionKind::Variable => 6,
        CompletionKind::Module => 9,
    };
    let mut item = json!({
        "label": found.name,
        "kind": kind,
        // The client keeps this order.
        "sortText": format!("{place:05}"),
        "detail": found.detail,
    });
    if let Some(text) = markdown(&found.text) {
        item["documentation"] = text;
    }
    if let Some(range) = range {
        item["textEdit"] = json!({ "range": range, "newText": found.name });
    }
    item
}

fn signature_help(found: &SignatureHelp) -> Value {
    let signatures = found.signatures.iter().map(|one| {
        let mut start = one.before;
        // The client highlights the first parameter for a place that the list does not have,
        // so a call with too many arguments gets no list.
        let params = if found.argument < one.params.len().max(1) { &one.params[..] } else { &[] };
        let parameters: Vec<Value> = params
            .iter()
            .map(|param| {
                let end = start + param.len();
                let label = [start, end].map(|at| utf16_len(&one.label.as_bytes()[..at]));
                start = end + ", ".len();
                json!({ "label": label })
            })
            .collect();
        let mut signature = json!({ "label": one.label, "parameters": parameters });
        if let Some(text) = markdown(&one.text) {
            signature["documentation"] = text;
        }
        signature
    });
    json!({
        "signatures": signatures.collect::<Vec<_>>(),
        "activeSignature": found.best,
        "activeParameter": found.argument,
    })
}

fn document_symbol(lines: &[&[u8]], symbol: &Symbol) -> Value {
    // The numbers of the protocol. It has none for an alias, so that is an interface.
    let kind = match symbol.kind {
        SymbolKind::Class => 5,
        SymbolKind::Method => 6,
        SymbolKind::Field => 8,
        SymbolKind::Enum => 10,
        SymbolKind::Alias => 11,
        SymbolKind::Function => 12,
        SymbolKind::Variable => 13,
    };
    let children: Vec<Value> = symbol.children.iter().map(|child| document_symbol(lines, child)).collect();
    json!({
        "name": symbol.name,
        "kind": kind,
        "range": range_of(lines, symbol.range.clone()),
        "selectionRange": range_of(lines, symbol.place.clone()),
        "children": children,
    })
}

/// The names that the protocol has for the types of tokens. A token names its type by the place
/// in this list.
const TOKEN_TYPES: [(TokenType, &str); 10] = [
    (TokenType::Keyword, "keyword"),
    (TokenType::Operator, "operator"),
    (TokenType::Number, "number"),
    (TokenType::String, "string"),
    (TokenType::Type, "type"),
    (TokenType::Variable, "variable"),
    (TokenType::Parameter, "parameter"),
    (TokenType::Property, "property"),
    (TokenType::Function, "function"),
    (TokenType::Method, "method"),
];

/// Five numbers for each token: how many lines and units it starts after the one before it,
/// its length, its type, and its modifiers, of which there are none.
fn token_numbers(lines: &[&[u8]], tokens: &[TypedToken]) -> Vec<u32> {
    let mut last = Position { line: 0, character: 0 };
    let numbers = tokens.iter().flat_map(|token| {
        let start = position(lines, token.span.line, token.span.column as usize - 1);
        let end = position(lines, token.span.line, token.span.end_column as usize - 1);
        let is_same_line = start.line == last.line;
        let units = start.character - if is_same_line { last.character } else { 0 };
        let kind = TOKEN_TYPES.iter().position(|(kind, _)| *kind == token.kind).expect("the list has each type");
        let numbers = [start.line - last.line, units, end.character - start.character, kind as u32, 0];
        last = start;
        numbers
    });
    numbers.collect()
}

/// The file to open for a source. The checker carries its description of Lua inside it, so
/// the editor gets a copy in the cache.
fn file_of(checker: &Checker, path: &str) -> Result<String> {
    let Some(carried) = checker.shipped_source(path) else { return Ok(path.to_string()) };
    let file = nvim::cache_dir()?.with_file_name("lsp").join(format!("{}.lua", path.trim_matches(['<', '>'])));
    if files::read(&file)?.as_deref() != Some(carried) {
        files::write(&file, carried)?;
    }
    files::absolute(&file)
}

/// What a request asks about: a file that is open, and the byte at the cursor.
struct Cursor {
    path: String,
    at: usize,
}

struct Server {
    /// What the server knows about the project, with the text of each open file.
    keeper: Keeper,
    /// The file with the newest text, which a check reads first, before something asks about it.
    to_read: Option<String>,
    /// When the check of the whole project goes on, until it is done.
    check_at: Option<Instant>,
    /// The files whose text changed since the last check of the whole project.
    edited: BTreeSet<String>,
    /// The files that the client shows diagnostics of.
    shown: BTreeSet<String>,
    /// Why the last build failed.
    build_problem: Option<String>,
    is_shut_down: bool,
}

/// The work that no request waits for
impl Server {
    /// Does one piece of the check: it reads the file that someone typed in, or it checks one
    /// file of the project.
    fn work(&mut self) -> Result<()> {
        if let Some(path) = self.to_read.take() {
            return self.keeper.ask(|checker| {
                checker.prepare(&path);
                Ok(())
            });
        }
        if self.keeper.ask(|checker| Ok(checker.check_next()))? {
            return Ok(());
        }
        self.check_at = None;
        let report = self.keeper.ask(Checker::check)?;
        self.show(&report)
    }

    fn check_project(&mut self, at: Instant) {
        self.keeper.is_stale = true;
        self.check_at = Some(at);
    }

    /// Runs the build scripts, whose modules the next check reads. A problem that lasts for
    /// several saves is shown once.
    fn build(&mut self) {
        let root = Path::new(&self.keeper.root);
        let problem = build::run(root, root, false).err().map(|Error(problem)| problem);
        if let Some(problem) = problem.as_ref().filter(|_| problem != self.build_problem) {
            warn(problem);
        }
        self.build_problem = problem;
    }

    fn full_path(&self, path: &str) -> String {
        format!("{}/{path}", self.keeper.root)
    }

    /// The text of a file, as the client has it.
    fn text(&self, path: &str) -> Result<Vec<u8>> {
        match self.keeper.buffers.get(path) {
            Some(text) => Ok(text.clone().into_bytes()),
            None => Ok(files::read(Path::new(&self.full_path(path)))?.unwrap_or_default()),
        }
    }

    /// Whether the client has a text that does not parse and that is not on disk, as in the
    /// middle of an edit.
    fn is_half_written(&self, findings: &[Finding]) -> Result<bool> {
        for finding in findings.iter().filter(|finding| finding.code == Code::Syntax) {
            let Some(text) = self.keeper.buffers.get(&finding.path) else { continue };
            if files::read(Path::new(&self.full_path(&finding.path)))?.as_deref() != Some(text.as_bytes()) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Shows what a check of the whole project found. Half-written code gives wrong findings in
    /// the files that use it or that it uses, so only the edited files then show new ones.
    fn show(&mut self, report: &Report) -> Result<()> {
        let edited = std::mem::take(&mut self.edited);
        let mut by_path: BTreeMap<String, Vec<&Finding>> =
            self.shown.iter().map(|path| (path.clone(), Vec::new())).collect();
        for finding in &report.findings {
            by_path.entry(finding.path.clone()).or_default().push(finding);
        }
        if self.is_half_written(&report.findings)? {
            by_path.retain(|path, _| edited.contains(path));
        }
        for (path, findings) in by_path {
            if findings.is_empty() {
                self.shown.remove(&path);
            } else {
                self.shown.insert(path.clone());
            }
            let full = self.full_path(&path);
            let text = self.text(&path)?;
            let lines = lines_of(&text);
            let show = |finding: &&Finding| diagnostic(finding, report.levels.of(finding.code), &lines);
            let diagnostics: Vec<Value> = findings.iter().map(show).collect();
            let params = json!({ "uri": uri_from_path(&full), "diagnostics": diagnostics });
            notify("textDocument/publishDiagnostics", params);
        }
        Ok(())
    }

    /// Takes the new text of a file, and checks the project once nobody types.
    fn take_text(&mut self, path: String, text: String) {
        self.keeper.buffers.insert(path.clone(), text);
        self.edited.insert(path.clone());
        self.to_read = Some(path);
        self.check_project(Instant::now() + PAUSE);
    }
}

/// Requests and notifications
impl Server {
    /// The path of a document below the root, or None for one outside it.
    fn path_of(&self, document: &Document) -> Option<String> {
        let path = path_from_uri(&document.uri);
        path.strip_prefix(&self.keeper.root)?.strip_prefix('/').map(str::to_string)
    }

    fn cursor(&self, params: Value) -> Result<Option<Cursor>> {
        let params: DocumentParams = read_params(params)?;
        let place = self.path_of(&params.text_document).zip(params.position);
        Ok(place.and_then(|(path, position)| {
            let at = byte_at(self.keeper.buffers.get(&path)?, position);
            Some(Cursor { path, at })
        }))
    }

    fn react(&mut self, method: &str, params: Value) -> Result<()> {
        match method {
            "initialized" => {
                // A check of the project reports a manifest or a lock that it cannot read.
                if let Ok(Some(problem)) = deps::install_problem(Some(Path::new(&self.keeper.root))) {
                    warn(&problem);
                }
                self.check_project(Instant::now())
            }
            "textDocument/didSave" => {
                self.build();
                self.check_project(Instant::now())
            }
            "textDocument/didOpen" => {
                let params: DocumentParams = read_params(params)?;
                if let Some((path, text)) = self.path_of(&params.text_document).zip(params.text_document.text) {
                    self.take_text(path, text);
                }
            }
            "textDocument/didChange" => {
                let mut params: DocumentParams = read_params(params)?;
                if let Some((path, last)) = self.path_of(&params.text_document).zip(params.content_changes.pop()) {
                    self.take_text(path, last.text);
                }
            }
            "textDocument/didClose" => {
                let params: DocumentParams = read_params(params)?;
                if let Some(path) = self.path_of(&params.text_document) {
                    self.keeper.buffers.remove(&path);
                    self.to_read.take_if(|to_read| *to_read == path);
                    self.edited.insert(path);
                    self.check_project(Instant::now() + PAUSE);
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Answers a request, or gives None when the server does not know its method.
    fn answer(&mut self, method: &str, params: Value) -> Option<Result<Value>> {
        Some(match method {
            "initialize" => self.initialize(params),
            "shutdown" => {
                self.is_shut_down = true;
                Ok(Value::Null)
            }
            "textDocument/hover" => self.ask_at(params, |checker, &Cursor { ref path, at }| {
                let text = checker.hover(path, at);
                Ok(text.map_or(Value::Null, |text| json!({ "contents": markdown(&text) })))
            }),
            "textDocument/codeAction" => self.code_actions(params),
            "textDocument/completion" => self.complete(params),
            "textDocument/definition" => self.ask_at(params, |checker, &Cursor { ref path, at }| {
                checker.definition(path, at).iter().map(|origin| location(checker, origin)).collect()
            }),
            "textDocument/documentHighlight" => self.highlight(params),
            "textDocument/documentSymbol" => self.document_symbols(params),
            "textDocument/semanticTokens/full" => self.semantic_tokens(params),
            "textDocument/formatting" => self.format(params),
            "textDocument/prepareRename" => self.prepare_rename(params),
            "textDocument/references" => self.references(params),
            "textDocument/rename" => self.rename(params),
            "textDocument/signatureHelp" => self.ask_at(params, |checker, &Cursor { ref path, at }| {
                Ok(checker.signature_help(path, at).map_or(Value::Null, |found| signature_help(&found)))
            }),
            _ => return None,
        })
    }

    fn initialize(&mut self, params: Value) -> Result<Value> {
        let params: InitializeParams = read_params(params)?;
        let folder = params.workspace_folders.unwrap_or_default().into_iter().next();
        if let Some(uri) = folder.map(|folder| folder.uri).or(params.root_uri) {
            self.keeper.root = path_from_uri(&uri);
        }
        Ok(json!({
            "serverInfo": { "name": "nvl" },
            "capabilities": {
                "textDocumentSync": { "openClose": true, "change": 1, "save": true },
                "hoverProvider": true,
                "definitionProvider": true,
                "documentHighlightProvider": true,
                "documentFormattingProvider": true,
                "documentSymbolProvider": true,
                "referencesProvider": true,
                "renameProvider": { "prepareProvider": true },
                "codeActionProvider": { "codeActionKinds": ["quickfix"] },
                "completionProvider": { "triggerCharacters": [".", ":", "'", "\""] },
                "semanticTokensProvider": {
                    "legend": { "tokenTypes": TOKEN_TYPES.map(|(_, name)| name), "tokenModifiers": [] },
                    "full": true,
                },
                "signatureHelpProvider": { "triggerCharacters": ["(", ","] },
            },
        }))
    }

    /// Asks the checker about the place of a request, when its file is open.
    fn ask_at(
        &mut self,
        params: Value,
        question: impl Fn(&Checker, &Cursor) -> Result<Value>,
    ) -> Result<Value> {
        let Some(cursor) = self.cursor(params)? else { return Ok(Value::Null) };
        self.keeper.ask(|checker| question(checker, &cursor))
    }

    fn complete(&mut self, params: Value) -> Result<Value> {
        let Some(Cursor { path, at }) = self.cursor(params)? else { return Ok(Value::Null) };
        let found = self.keeper.ask(|checker| Ok(checker.completions(&path, at)))?;
        let lines = lines_of(self.keeper.buffers[&path].as_bytes());
        let range = found.replaces.map(|bytes| range_of(&lines, bytes));
        let item = |(i, one)| completion_item(one, i + 1, range.as_ref());
        Ok(found.items.iter().enumerate().map(item).collect())
    }

    fn highlight(&mut self, params: Value) -> Result<Value> {
        // The protocol's numbers for a place that reads a name, and for one that writes it.
        const READ: u32 = 2;
        const WRITE: u32 = 3;
        let Some(Cursor { path, at }) = self.cursor(params)? else { return Ok(Value::Null) };
        let found = self.keeper.ask(|checker| Ok(checker.highlights(&path, at)))?;
        let lines = lines_of(self.keeper.buffers[&path].as_bytes());
        let highlights = found.iter().map(|one| {
            let start = position(&lines, one.span.line, one.span.column as usize - 1);
            let end = position(&lines, one.span.line, one.span.end_column as usize - 1);
            json!({ "range": { "start": start, "end": end }, "kind": if one.is_write { WRITE } else { READ } })
        });
        Ok(highlights.collect())
    }

    fn document_symbols(&mut self, params: Value) -> Result<Value> {
        let params: DocumentParams = read_params(params)?;
        let Some(path) = self.path_of(&params.text_document) else {
            return Ok(Value::Null);
        };
        let symbols = self.keeper.ask(|checker| Ok(checker.symbols(&path)))?;
        let text = self.text(&path)?;
        let lines = lines_of(&text);
        Ok(symbols.iter().map(|symbol| document_symbol(&lines, symbol)).collect())
    }

    fn semantic_tokens(&mut self, params: Value) -> Result<Value> {
        let params: DocumentParams = read_params(params)?;
        let Some(path) = self.path_of(&params.text_document) else {
            return Ok(Value::Null);
        };
        let tokens = self.keeper.ask(|checker| Ok(checker.typed_tokens(&path)))?;
        let text = self.text(&path)?;
        Ok(json!({ "data": token_numbers(&lines_of(&text), &tokens) }))
    }

    /// Lays a file out as `nvl fmt` does, which has no options.
    fn format(&mut self, params: Value) -> Result<Value> {
        let params: DocumentParams = read_params(params)?;
        let Some(path) = self.path_of(&params.text_document) else {
            return Ok(Value::Null);
        };
        let Some(old) = self.keeper.buffers.get(&path).cloned() else {
            return Ok(Value::Null);
        };
        if !self.keeper.ask(|checker| Ok(checker.is_hand_written(&path)))? {
            return Ok(json!([]));
        }
        Ok(text_edits(old.as_bytes(), &fixed(&path, old.as_bytes(), &[])?))
    }

    /// Offers the fix of each finding that starts in the lines of the range.
    fn code_actions(&mut self, params: Value) -> Result<Value> {
        let CodeActionParams { text_document, range } = read_params(params)?;
        let Some(path) = self.path_of(&text_document) else { return Ok(Value::Null) };
        if !self.keeper.ask(|checker| Ok(checker.is_hand_written(&path)))? {
            return Ok(json!([]));
        }
        let report = self.keeper.ask(Checker::check)?;
        // Half-written code gives wrong findings in the files that use it, and so wrong fixes.
        if self.is_half_written(&report.findings)? {
            return Ok(json!([]));
        }
        let lines = range.start.line + 1..=range.end.line + 1;
        let text = self.text(&path)?;
        let mut actions = Vec::new();
        for finding in report.findings.iter().filter(|finding| finding.path == path && lines.contains(&finding.span.line)) {
            let Some(fix) = &finding.fix else { continue };
            let edits = text_edits(&text, &fixed(&path, &text, fix)?);
            actions.push(json!({
                "title": format!("Fix {}: {}", finding.code, finding.message),
                "kind": "quickfix",
                "edit": { "changes": { uri_from_path(&self.full_path(&path)): edits } },
            }));
        }
        Ok(json!(actions))
    }

    fn references(&mut self, params: Value) -> Result<Value> {
        let ReferenceParams { context } = read_params(params.clone())?;
        let Some(Cursor { path, at }) = self.cursor(params)? else { return Ok(Value::Null) };
        let places = self.keeper.ask(|checker| Ok(checker.references(&path, at, context.include_declaration)))?;
        let mut locations = Vec::new();
        for (path, places) in places {
            let text = self.text(&path)?;
            let (uri, lines) = (uri_from_path(&self.full_path(&path)), lines_of(&text));
            locations.extend(places.into_iter().map(|place| json!({ "uri": uri, "range": range_of(&lines, place) })));
        }
        Ok(json!(locations))
    }

    fn prepare_rename(&mut self, params: Value) -> Result<Value> {
        let Some(Cursor { path, at }) = self.cursor(params)? else { return Ok(Value::Null) };
        let name = self.keeper.ask(|checker| Ok(checker.renamed_name(&path, at)))??;
        Ok(json!(range_of(&lines_of(self.keeper.buffers[&path].as_bytes()), name)))
    }

    fn rename(&mut self, params: Value) -> Result<Value> {
        let RenameParams { new_name } = read_params(params.clone())?;
        let Some(Cursor { path, at }) = self.cursor(params)? else { return Ok(Value::Null) };
        let places = self.keeper.ask(|checker| Ok(checker.rename(&path, at, &new_name)))??;
        let mut changes = serde_json::Map::new();
        for (path, places) in places {
            let text = self.text(&path)?;
            let lines = lines_of(&text);
            let edit = |place: Range<usize>| json!({ "range": range_of(&lines, place), "newText": new_name });
            changes.insert(uri_from_path(&self.full_path(&path)), places.into_iter().map(edit).collect());
        }
        Ok(json!({ "changes": changes }))
    }

    fn handle(&mut self, message: Message) {
        let Some(method) = message.method else { return };
        let Some(id) = message.id else {
            if let Err(Error(text)) = self.react(&method, message.params) {
                eprintln!("nvl: {text}");
            }
            return;
        };
        let (code, text) = match self.answer(&method, message.params) {
            Some(Ok(result)) => return send(json!({ "id": id, "result": result })),
            Some(Err(Error(text))) => (REQUEST_FAILED, text),
            None => (METHOD_NOT_FOUND, format!("nvl does not support {method}")),
        };
        send(json!({ "id": id, "error": { "code": code, "message": text } }));
    }

    /// The next message, or None when there is work to do before it comes. Messages that came
    /// in go first.
    fn next_message(&self, messages: &Receiver<Message>) -> std::result::Result<Option<Message>, RecvTimeoutError> {
        let Some(at) = self.check_at else {
            return messages.recv().map(Some).map_err(|_| RecvTimeoutError::Disconnected);
        };
        match messages.recv_timeout(at.saturating_duration_since(Instant::now())) {
            Err(RecvTimeoutError::Timeout) => Ok(None),
            message => message.map(Some),
        }
    }

    fn serve(&mut self, messages: &Receiver<Message>) {
        while let Ok(message) = self.next_message(messages) {
            match message {
                Some(message) if message.method.as_deref() == Some("exit") => return,
                Some(message) => self.handle(message),
                None => {
                    if let Err(Error(text)) = self.work() {
                        self.check_at = None;
                        notify("window/logMessage", json!({ "type": 1, "message": format!("nvl: {text}") }));
                    }
                }
            }
        }
    }
}

fn location(checker: &Checker, origin: &Origin) -> Result<Value> {
    let text = checker.text_of(&origin.path);
    let at = position(&lines_of(&text), origin.line, origin.column as usize - 1);
    Ok(json!({ "uri": uri_from_path(&file_of(checker, &origin.path)?), "range": { "start": at, "end": at } }))
}

/// Serves one client until it leaves. Returns the exit status, which says whether the client
/// ended the server as the protocol wants.
pub fn run() -> Result<u8> {
    let (sender, messages) = channel();
    std::thread::spawn(move || listen(&sender));
    crate::check::with_deep_stack(move || {
        let keeper = Keeper::new(Path::new("."))?;
        let mut server = Server {
            keeper,
            to_read: None,
            check_at: None,
            edited: BTreeSet::new(),
            shown: BTreeSet::new(),
            build_problem: None,
            is_shut_down: false,
        };
        server.serve(&messages);
        Ok(u8::from(!server.is_shut_down))
    })
}
