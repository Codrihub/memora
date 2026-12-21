//! Key presets: every preset tool exists in the catalog, appears once, and its scopes
//! are valid. `full` covers the whole catalog.
use memora_mcp::{catalog, is_catalog_tool, key_presets};

#[test]
fn presets_only_name_real_tools_once() {
    let cat: std::collections::BTreeSet<&str> = catalog().iter().map(|t| t.name).collect();
    let presets = key_presets();
    let names: Vec<&str> = presets.iter().map(|p| p.name).collect();
    assert_eq!(names, ["reader", "notes", "kanban", "full"]);
    for p in &presets {
        for s in p.scopes {
            assert!(
                ["mcp", "read", "write", "admin"].contains(s),
                "{}: bad scope {s}",
                p.name
            );
        }
        match &p.tools {
            None => assert_eq!(p.name, "full"),
            Some(list) => {
                let mut seen = std::collections::BTreeSet::new();
                for t in list {
                    assert!(is_catalog_tool(t), "{}: unknown tool {t}", p.name);
                    assert!(seen.insert(*t), "{}: duplicate {t}", p.name);
                    assert!(cat.contains(t));
                }
                assert!(list.len() < cat.len(), "{}: should be a subset", p.name);
            }
        }
    }
    let reader = presets.iter().find(|p| p.name == "reader").unwrap();
    assert!(!reader.tools.as_ref().unwrap().contains(&"save_memory"));
}

/// Every tool a preset lists can really be called with the preset's scopes, the reader
/// changes nothing, and the board preset can only change the cards and lanes of boards.
#[test]
fn presets_match_their_scopes() {
    for p in key_presets() {
        for t in p.tools.iter().flatten() {
            if let Some(need) = memora_mcp::required_scope(t) {
                assert!(p.scopes.contains(&need), "{}: {t} needs {need}", p.name);
            }
        }
        assert!(
            !p.scopes.contains(&"admin"),
            "{}: no preset grants admin",
            p.name
        );
    }
    let presets = key_presets();
    let tools = |n: &str| {
        presets
            .iter()
            .find(|p| p.name == n)
            .unwrap()
            .tools
            .clone()
            .unwrap()
    };
    for t in tools("reader") {
        assert!(
            memora_mcp::required_scope(t).is_none(),
            "reader: {t} changes the vault"
        );
    }
    // Every tool that can change a note outside a board's cards and lanes.
    for t in [
        "kanban_embed",
        "kanban_board",
        "save_memory",
        "patch_memory",
        "create_memory",
        "delete_memory",
        "move_memory",
    ] {
        assert!(!tools("kanban").contains(&t), "kanban: {t}");
    }
    // The notes preset can do everything the reader can.
    for t in tools("reader") {
        assert!(tools("notes").contains(&t), "notes lacks reader tool {t}");
    }
    // What the board preset leaves out, the notes preset has.
    for t in ["kanban_board", "kanban_embed"] {
        assert!(tools("notes").contains(&t), "notes: {t}");
    }
}
