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
