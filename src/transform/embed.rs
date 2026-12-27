//! Replaces each `embed.text 'path'` with the content of the file.
use super::{Module, Replacement, each_node};
use crate::parser::{Kind, Next, NodeId, Op};
use crate::{Result, literal, virtual_module};

fn quote(content: &[u8]) -> Vec<u8> {
    let mut out = vec![b'"'];
    for byte in content {
        match byte {
            b'\\' | b'"' => out.extend_from_slice(&[b'\\', *byte]),
            0..=31 | 127 => out.extend_from_slice(format!("\\{byte:03}").as_bytes()),
            _ => out.push(*byte),
        }
    }
    out.push(b'"');
    out
}

fn is_embed(module: Option<&str>) -> bool {
    module.and_then(virtual_module::kind) == Some("embed")
}

/// The method of the `embed` module that `node` reads, such as `text`.
fn embed_method<'a>(module: &Module<'a>, node: NodeId) -> Option<&'a [u8]> {
    let Kind::Index { left, op: Op::Dot, right, .. } = module.tree.kind(node) else { return None };
    is_embed(module.requires().module_of(*left)).then(|| module.tree.node_text(*right))
}

fn replacement(module: &Module, call: NodeId) -> Result<Option<Vec<u8>>> {
    let Kind::Call { left, op: None | Some(Op::Paren), arguments, .. } = module.tree.kind(call) else {
        return Ok(None);
    };
    let loaded = module.requires().calls.get(&call).filter(|loaded| loaded.passed.is_none());
    let loaded = loaded.and_then(|loaded| loaded.module.as_deref());
    if let Some(id) = loaded.filter(|id| is_embed(Some(id))) {
        let message = format!("nvl: virtual module '{id}' was not evaluated at build time");
        let message = literal::quote(message.as_bytes());
        return Ok(Some([b"{ text = function() error(", &message[..], b", 2) end }"].concat()));
    }
    let Some(method) = embed_method(module, *left) else { return Ok(None) };
    if method != b"text" {
        let method = String::from_utf8_lossy(method);
        return module.fail(call, format_args!("virtual module 'embed' has no method {method}"));
    }
    let path = arguments.items.first().and_then(|path| module.tree.string_value(*path));
    let Some(path) = path.and_then(|path| String::from_utf8(path).ok()) else {
        return module.fail(call, "virtual module 'embed'.text needs a literal path");
    };
    match std::fs::read(module.build.asset_root.join(&path)) {
        Ok(content) => Ok(Some(quote(&content))),
        Err(error) => module.fail(call, format_args!("cannot embed {path}: {error}")),
    }
}

pub fn pass(module: &Module) -> Result<Vec<Replacement>> {
    let mut out = Vec::new();
    each_node(module.tree, |node| {
        let Some(text) = replacement(module, node)? else { return Ok(Next::Go) };
        out.push(Replacement { span: module.tree.span(node), text });
        Ok(Next::Skip)
    })?;
    Ok(out)
}
