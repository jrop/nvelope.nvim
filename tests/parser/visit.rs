use super::show::clean;
use nvelope::parser::{Kind, Next, NodeId, Tree, Visit};

fn name(kind: &Kind) -> String {
    let text = format!("{kind:?}");
    text.split(' ').next().unwrap().to_string()
}

/// Every call of a visitor, such as `Enter Return`, and what `next` says after each.
fn log(source: &str, next: impl Fn(Visit, &Kind) -> Next) -> Vec<String> {
    let tree = clean(source);
    let mut out = Vec::new();
    tree.visit(tree.root, |visit, node, _| {
        out.push(format!("{visit:?} {}", name(tree.kind(node))));
        next(visit, tree.kind(node))
    });
    out
}

fn entered(log: Vec<String>) -> Vec<String> {
    log.iter().filter_map(|line| line.strip_prefix("Enter ").map(str::to_string)).collect()
}

#[test]
fn enters_nodes_depth_first_in_source_order() {
    let wanted = ["Chunk", "Block", "Local", "Name", "Binary", "Name", "Name"];
    assert_eq!(entered(log("local x = a + b", |_, _| Next::Go)), wanted);
}

#[test]
fn leaves_each_node_after_its_children() {
    let wanted = [
        "Enter Chunk", "Enter Block", "Enter Return", "Enter Name", "Leave Name", "Leave Return",
        "Leave Block", "Leave Chunk",
    ];
    assert_eq!(log("return a", |_, _| Next::Go), wanted);
}

#[test]
fn passes_the_nearest_enclosing_node_as_the_parent() {
    let tree = clean("return -a");
    let shown = |tree: &Tree, node: Option<NodeId>| node.map_or("nil".into(), |node| name(tree.kind(node)));
    let mut seen = Vec::new();
    tree.visit(tree.root, |visit, node, parent| {
        if visit == Visit::Enter || matches!(tree.kind(node), Kind::Unary { .. }) {
            seen.push(format!("{} > {}", shown(&tree, parent), shown(&tree, Some(node))));
        }
        Next::Go
    });
    let wanted = [
        "nil > Chunk", "Chunk > Block", "Block > Return", "Return > Unary", "Unary > Name", "Return > Unary",
    ];
    assert_eq!(seen, wanted);
}

fn skips_binary(_: Visit, kind: &Kind) -> Next {
    if matches!(kind, Kind::Binary { .. }) { Next::Skip } else { Next::Go }
}

#[test]
fn skips_the_children_but_still_leaves_the_node() {
    let wanted = [
        "Enter Chunk", "Enter Block", "Enter Return", "Enter Binary", "Leave Binary", "Leave Return",
        "Leave Block", "Leave Chunk",
    ];
    assert_eq!(log("return a + b", skips_binary), wanted);
}

#[test]
fn continues_with_the_next_sibling() {
    let wanted = ["Chunk", "Block", "Return", "Binary", "Name"];
    assert_eq!(entered(log("return a + b, c", skips_binary)), wanted);
}

#[test]
fn ends_the_walk_when_it_enters_a_node_without_leaving_any() {
    let stops = |_, kind: &Kind| if matches!(kind, Kind::Return { .. }) { Next::Stop } else { Next::Go };
    assert_eq!(log("return a", stops), ["Enter Chunk", "Enter Block", "Enter Return"]);
}

#[test]
fn ends_the_walk_when_it_leaves_a_node() {
    let stops = |visit, kind: &Kind| {
        let is_name = matches!(kind, Kind::Name { .. });
        if visit == Visit::Leave && is_name { Next::Stop } else { Next::Go }
    };
    let wanted = ["Enter Chunk", "Enter Block", "Enter Return", "Enter Name", "Leave Name"];
    assert_eq!(log("return a, b", stops), wanted);
}

#[test]
fn walks_trees_deeper_than_the_call_stack_allows() {
    let depth = 20_000;
    let entered = entered(log(&format!("return 1{}", "+1".repeat(depth)), |_, _| Next::Go));
    assert_eq!(entered.iter().filter(|name| *name == "Binary").count(), depth);
}

#[test]
fn accepts_a_subtree_as_the_root_with_no_parent() {
    let tree = clean("return a");
    let mut seen = Vec::new();
    tree.visit(tree.statements(tree.body())[0], |visit, node, parent| {
        if visit == Visit::Enter {
            seen.push((name(tree.kind(node)), parent.map(|parent| name(tree.kind(parent)))));
        }
        Next::Go
    });
    assert_eq!(seen, [("Return".into(), None), ("Name".into(), Some("Return".into()))]);
}
