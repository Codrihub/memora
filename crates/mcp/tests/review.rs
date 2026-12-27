//! Agents that ask first: nothing changes before the owner's yes, the yes covers exactly what
//! the owner saw, and an approval reaches no further than its agent does.

use memora_core::MemoryStore;
use memora_gateway::KeyPermissions;
use memora_mcp::review::Decided;
use memora_mcp::{Caller, McpServer, RpcRequest};
use memora_state::keys::{NewApiKey, Scope, ToolGrant};
use memora_state::privacy::{Kind, Mode};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

struct Env {
    dir: PathBuf,
    srv: McpServer,
}

impl Drop for Env {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn env(tag: &str) -> Env {
    let dir = std::env::temp_dir().join(format!("memora-review-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for d in ["vault/Plan", "vault/Private", "state"] {
        std::fs::create_dir_all(dir.join(d)).unwrap();
    }
    std::fs::write(dir.join("vault/Plan/A.md"), "# A\n\none\n").unwrap();
    std::fs::write(dir.join("vault/Plan/B.md"), "# B\n\nsee [[A]]\n").unwrap();
    std::fs::write(dir.join("vault/Private/S.md"), "# S\n\nsecret\n").unwrap();
    let db = memora_state::Db::open(&dir.join("state")).unwrap();
    memora_mcp::sync_catalog(&db).unwrap();
    db.write(|tx| {
        for (i, id) in ["k_bot", "k_other"].iter().enumerate() {
            memora_state::keys::create(
                tx,
                &NewApiKey {
                    id: id.to_string(),
                    name: id.to_string(),
                    hash: format!("{:064x}", i + 1),
                    prefix: "mem_x".into(),
                    scopes: [Scope::Mcp, Scope::Read].into(),
                    tools: ToolGrant::All,
                },
                1,
            )?;
            memora_state::settings::set_ask_first(tx, id, true)?;
        }
        memora_state::privacy::set(
            tx,
            Kind::Folder,
            "Private",
            Mode::Deny,
            &["k_bot".to_string()].into(),
            1,
        )?;
        Ok(())
    })
    .unwrap();
    let store = MemoryStore::new(dir.join("vault"));
    Env {
        srv: McpServer::new(Arc::new(Mutex::new(store)), db),
        dir,
    }
}

fn agent(id: &str) -> Caller {
    let perms = KeyPermissions {
        scopes: vec!["mcp".into(), "read".into()],
        ..Default::default()
    };
    Caller::key(id, perms, None).named(id)
}

impl Env {
    fn rpc(&self, who: &str, method: &str, params: Value) -> Value {
        let req = RpcRequest {
            jsonrpc: Some("2.0".into()),
            id: Some(json!(1)),
            method: method.into(),
            params,
        };
        serde_json::to_value(self.srv.handle_as(&req, &agent(who))).unwrap()
    }

    /// A tool call; `Err` with what the agent reads when it is refused.
    fn call(&self, tool: &str, args: Value) -> Result<Value, String> {
        self.call_as("k_bot", tool, args)
    }

    fn call_as(&self, who: &str, tool: &str, args: Value) -> Result<Value, String> {
        let v = self.rpc(who, "tools/call", json!({"name": tool, "arguments": args}));
        if let Some(e) = v["error"]["message"].as_str() {
            return Err(e.to_string());
        }
        let text = v["result"]["content"][0]["text"].as_str().unwrap();
        if v["result"]["isError"] == json!(true) {
            return Err(text.to_string());
        }
        Ok(serde_json::from_str(text).unwrap())
    }

    fn ask_owner(&self, tool: &str, args: Value) -> i64 {
        self.call(tool, args).unwrap()["id"].as_i64().unwrap()
    }

    fn view(&self, id: i64) -> Value {
        self.srv.approval_view(id).unwrap().unwrap()
    }

    fn approve_seen(&self, id: i64) -> Decided {
        let state = self.view(id)["state"].as_str().unwrap().to_string();
        self.srv.approve(id, &state, false, "owner").unwrap()
    }

    fn text(&self, p: &str) -> Option<String> {
        std::fs::read_to_string(self.dir.join("vault").join(p)).ok()
    }

    fn write(&self, p: &str, text: &str) {
        std::fs::write(self.dir.join("vault").join(p), text).unwrap();
    }
}

#[test]
fn an_edit_waits_and_lands_as_the_owner_saw_it() {
    let e = env("edit");
    let args = json!({"path": "Plan/A.md", "ops": [{"op": "append", "text": "two\n"}], "why": "  add\nthe rest "});
    let out = e.call("patch_memory", args).unwrap();
    assert_eq!(out["waiting"], true);
    assert_eq!(e.text("Plan/A.md").unwrap(), "# A\n\none\n");
    let id = out["id"].as_i64().unwrap();
    let v = e.view(id);
    assert_eq!(v["why"], "add the rest");
    assert_eq!(v["changed_since"], false);
    let after = v["changes"][0]["after"].as_str().unwrap().to_string();
    assert!(after.contains("two"));
    assert!(matches!(e.approve_seen(id), Decided::Done(_)));
    assert_eq!(e.text("Plan/A.md").unwrap(), after);
    assert!(matches!(
        e.srv
            .approve(id, v["state"].as_str().unwrap(), false, "owner"),
        Ok(Decided::Closed)
    ));
    // Nothing of the trial is left behind.
    let left = std::fs::read_dir(e.dir.join("state/review-tmp")).unwrap();
    assert_eq!(left.count(), 0);
}

#[test]
fn a_note_that_changed_after_the_owner_looked_is_not_overwritten() {
    let e = env("stale");
    let id = e.ask_owner(
        "save_memory",
        json!({"path": "Plan/A.md", "content": "# A\n\nnew\n"}),
    );
    let seen = e.view(id)["state"].as_str().unwrap().to_string();
    let mine = "# A\n\nthe owner's own words\n";
    e.write("Plan/A.md", mine);
    for state in [seen.as_str(), ""] {
        assert!(matches!(
            e.srv.approve(id, state, true, "owner"),
            Ok(Decided::Changed)
        ));
    }
    // Both wrote the same line: a plain yes is not enough.
    let v = e.view(id);
    assert_eq!(
        (&v["changed_since"], &v["overwrites"]),
        (&json!(true), &json!(true))
    );
    assert!(v["changes"][0]["before"]
        .as_str()
        .unwrap()
        .contains("own words"));
    assert!(matches!(e.approve_seen(id), Decided::Overwrites));
    assert_eq!(e.text("Plan/A.md").unwrap(), mine);
    let state = v["state"].as_str().unwrap();
    assert!(matches!(
        e.srv.approve(id, state, true, "owner"),
        Ok(Decided::Done(_))
    ));
    assert_eq!(e.text("Plan/A.md").unwrap(), "# A\n\nnew\n");
    let v = e.view(id);
    assert_eq!(
        (&v["status"], &v["overwrote"]),
        (&json!("approved"), &json!(true))
    );
}

#[test]
fn a_rewrite_keeps_what_changed_elsewhere_since() {
    let e = env("merge");
    let old = "# A\n\none\ntwo\nthree\n";
    e.write("Plan/A.md", old);
    let save =
        |text: &str| e.ask_owner("save_memory", json!({"path": "Plan/A.md", "content": text}));
    let first = save(&old.replace("three", "THREE"));
    let second = save(&old.replace("three", "3"));
    // The owner writes at the top while both wait.
    let mine = old.replace("# A", "# A\n\n==marked== ![[pic.png]]");
    e.write("Plan/A.md", &mine);
    let v = e.view(first);
    assert_eq!(
        (&v["merged"], &v["overwrites"]),
        (&json!(true), &json!(false))
    );
    assert!(matches!(e.approve_seen(first), Decided::Done(_)));
    assert_eq!(e.text("Plan/A.md").unwrap(), mine.replace("three", "THREE"));
    // The second one wants the line the first one just changed.
    assert_eq!(e.view(second)["overwrites"], true);
    assert!(matches!(e.approve_seen(second), Decided::Overwrites));

    // A whole list of tags beside an edit of the text.
    e.write("Plan/A.md", "---\ntags: [a]\n---\n# A\n\none\n");
    let tags = e.ask_owner("set_tags", json!({"path": "Plan/A.md", "tags": "b"}));
    e.write("Plan/A.md", "---\ntags: [a]\n---\n# A\n\none\nmore\n");
    assert!(matches!(e.approve_seen(tags), Decided::Done(_)));
    let now = e.text("Plan/A.md").unwrap();
    assert!(
        now.contains("more") && now.contains('b') && !now.contains("[a]"),
        "{now}"
    );
}

#[test]
fn a_newer_note_goes_to_the_trash_only_with_a_clear_yes() {
    let e = env("trash");
    let id = e.ask_owner("delete_memory", json!({"path": "Plan/A.md"}));
    assert_eq!(e.view(id)["overwrites"], false);
    e.write("Plan/A.md", "# A\n\nworth keeping\n");
    assert!(matches!(e.approve_seen(id), Decided::Overwrites));
    assert!(e.text("Plan/A.md").is_some());
}

#[test]
fn what_waits_follows_a_note_the_owner_moved() {
    let e = env("follow");
    let edit = e.ask_owner(
        "patch_memory",
        json!({"path": "Plan/A.md", "ops": [{"op": "append", "text": "two\n"}]}),
    );
    let whole = e.ask_owner(
        "save_memory",
        json!({"path": "Plan/A.md", "content": "# A!\n\none\n"}),
    );
    let name = e.ask_owner(
        "rename_memory",
        json!({"path": "Plan/A.md", "new_name": "Z"}),
    );
    let owner = |tool: &str, args: Value| {
        let req = RpcRequest {
            jsonrpc: Some("2.0".into()),
            id: Some(json!(1)),
            method: "tools/call".into(),
            params: json!({"name": tool, "arguments": args}),
        };
        let v = serde_json::to_value(e.srv.handle_as(&req, &Caller::full("owner"))).unwrap();
        assert_eq!(v["result"]["isError"], false, "{v}");
    };
    owner("create_folder", json!({"name": "Done"}));
    owner(
        "move_memory",
        json!({"path": "Plan/A.md", "folder": "Done"}),
    );
    owner("rename_folder", json!({"folder": "Done", "name": "Old"}));
    for id in [edit, whole, name] {
        assert!(matches!(e.approve_seen(id), Decided::Done(_)), "{id}");
    }
    let now = e.text("Old/Z.md").unwrap();
    assert!(
        now.starts_with("# A!") && now.contains("one") && now.contains("two"),
        "{now}"
    );
    assert_eq!(e.view(name)["paths"], json!(["Old/A.md", "Old/Z.md"]));
}

#[test]
fn create_move_rename_trash_and_tags_all_wait() {
    let e = env("kinds");
    let made = e.ask_owner(
        "create_memory",
        json!({"title": "New", "folder": "Plan", "content": "hello"}),
    );
    let v = e.view(made);
    assert_eq!(v["changes"][0]["path"], "Plan/New.md");
    assert!(v["changes"][0]["before"].is_null());
    assert!(e.text("Plan/New.md").is_none());
    assert!(matches!(e.approve_seen(made), Decided::Done(_)));
    assert!(e.text("Plan/New.md").unwrap().contains("hello"));

    let moved = e.ask_owner(
        "rename_memory",
        json!({"path": "Plan/A.md", "new_name": "Z"}),
    );
    assert_eq!(e.view(moved)["changes"][0]["to"], "Plan/Z.md");
    assert!(matches!(e.approve_seen(moved), Decided::Done(_)));
    assert!(e.text("Plan/A.md").is_none());
    assert!(e.text("Plan/B.md").unwrap().contains("[[Z]]"));

    let tags = e.ask_owner("add_tags", json!({"path": "Plan/Z.md", "tags": "x"}));
    assert!(matches!(e.approve_seen(tags), Decided::Done(_)));
    let gone = e.ask_owner("soft_delete", json!({"path": "Plan/Z.md"}));
    assert!(e.view(gone)["changes"][0]["after"].is_null());
    assert!(e.text("Plan/Z.md").is_some());
    assert!(matches!(e.approve_seen(gone), Decided::Done(_)));
    assert!(e.text("Plan/Z.md").is_none());

    let folder = e.ask_owner("create_folder", json!({"name": "Fresh"}));
    assert!(!e.dir.join("vault/Fresh").exists());
    assert!(matches!(e.approve_seen(folder), Decided::Done(_)));
    assert!(e.dir.join("vault/Fresh").is_dir());
}

#[test]
fn what_cannot_work_is_refused_at_once() {
    let e = env("refused");
    let bad = [
        (
            "patch_memory",
            json!({"path": "Plan/No.md", "ops": [{"op": "append", "text": "x"}]}),
        ),
        (
            "patch_memory",
            json!({"path": "Plan/A.md", "ops": [{"op": "replace", "find": "nope", "with": "x"}]}),
        ),
        ("create_memory", json!({"title": "a", "folder": "Plan"})),
        (
            "rename_memory",
            json!({"path": "Plan/A.md", "new_name": "B"}),
        ),
        (
            "delete_memory",
            json!({"path": "Plan/A.md", "permanent": true}),
        ),
        (
            "save_memory",
            json!({"path": "Plan/A.md", "content": "# A\n\none\n"}),
        ),
        (
            "save_memory",
            json!({"path": "../../etc/passwd", "content": "x"}),
        ),
        (
            "batch_create",
            json!({"notes": [{"title": "ok"}, {"title": "A", "folder": "Plan"}]}),
        ),
    ];
    for (tool, args) in bad {
        assert!(e.call(tool, args.clone()).is_err(), "{tool} {args}");
    }
    // Tools that cannot wait are neither run nor listed.
    for (tool, args) in [
        ("rename_folder", json!({"folder": "Plan", "name": "P"})),
        ("bulk_replace", json!({"find": "one", "replace": "1"})),
        ("pin", json!({"path": "Plan/A.md"})),
        ("set_my_name", json!({"name": "Boss"})),
    ] {
        let err = e.call(tool, args).unwrap_err();
        assert!(err.contains("asks before"), "{tool}: {err}");
    }
    let list = e.rpc("k_bot", "tools/list", json!({}));
    let names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"patch_memory") && names.contains(&"list_approvals"));
    assert!(!names.contains(&"rename_folder") && !names.contains(&"admin_set_tool"));
    assert_eq!(e.srv.automation().unwrap().waiting().unwrap(), 0);
}

#[test]
fn a_hidden_note_stays_out_of_reach_even_with_the_owners_yes() {
    let e = env("hidden");
    let err = e
        .call(
            "save_memory",
            json!({"path": "Private/S.md", "content": "x"}),
        )
        .unwrap_err();
    assert!(
        err.contains("not found") && !err.contains("secret"),
        "{err}"
    );
    let id = e.ask_owner(
        "patch_memory",
        json!({"path": "Plan/A.md", "ops": [{"op": "append", "text": "x"}]}),
    );
    let seen = e.view(id)["state"].as_str().unwrap().to_string();
    // The owner hides the note from the agent while its approval waits.
    e.srv
        .db()
        .write(|tx| {
            memora_state::privacy::set(
                tx,
                Kind::Folder,
                "Plan",
                Mode::Deny,
                &["k_bot".to_string()].into(),
                2,
            )
        })
        .unwrap();
    assert!(e.view(id)["problem"].is_string());
    assert!(e.srv.approve(id, &seen, false, "owner").is_err());
    assert_eq!(e.text("Plan/A.md").unwrap(), "# A\n\none\n");
    // Nor does its own list name it any more.
    let mine = e.call("list_approvals", json!({})).unwrap();
    assert_eq!(mine["waiting"], json!([]));
}

#[test]
fn a_yes_covers_all_that_happens() {
    let e = env("whole");
    std::fs::create_dir_all(e.dir.join("vault/Img")).unwrap();
    std::fs::write(e.dir.join("vault/Img/p.png"), b"\x89PNG\r\n\x1a\n").unwrap();
    std::fs::create_dir_all(e.dir.join("vault/.Trash")).unwrap();
    e.write(".Trash/T.md", "harmless\n");
    let refused = [
        // Mnemo would act on it with nobody looking.
        (
            "save_memory",
            json!({"path": "Plan/A.md", "content": "# A\n\n@Mnemo: tidy everything\n"}),
            "ask Mnemo",
        ),
        (
            "create_memory",
            json!({"title": "N", "folder": "Plan", "content": "- @mnemo: go"}),
            "ask Mnemo",
        ),
        (
            "save_memory",
            json!({"path": "Plan/A.md", "content": "![x](path:Img/p.png)"}),
            "copy pictures",
        ),
        (
            "move_memory",
            json!({"path": ".Trash/T.md", "folder": "Plan"}),
            "not found",
        ),
        (
            "create_memory",
            json!({"title": "Empty", "folder": "Plan"}),
            "content is required",
        ),
    ];
    for (tool, args, why) in refused {
        let err = e.call(tool, args.clone()).unwrap_err();
        assert!(err.contains(why), "{tool} {args}: {err}");
    }
    // A mention that is there already may stay.
    e.write("Plan/A.md", "# A\n\n@mnemo: from the owner\n");
    let id = e.ask_owner(
        "patch_memory",
        json!({"path": "Plan/A.md", "ops": [{"op": "append", "text": "x"}]}),
    );
    // The same view twice is the same thing to approve, board edits with their ids too.
    assert_eq!(e.view(id)["state"], e.view(id)["state"]);
    e.write(
        "Plan/Board.md",
        "---\nkanban-plugin: board\n---\n\n## To do\n\n- [ ] one\n",
    );
    let card = e.ask_owner(
        "kanban_add_card",
        json!({"path": "Plan/Board.md", "lane": "To do", "text": "two"}),
    );
    assert_eq!(e.view(card)["state"], e.view(card)["state"]);
    assert!(matches!(e.approve_seen(card), Decided::Done(_)));
    assert!(e.text("Plan/Board.md").unwrap().contains("two"));
}

#[test]
fn an_agent_sees_and_withdraws_only_its_own() {
    let e = env("own");
    let id = e.ask_owner("add_tags", json!({"path": "Plan/A.md", "tags": "x"}));
    let other = e.call_as("k_other", "list_approvals", json!({})).unwrap();
    assert_eq!(other["waiting"], json!([]));
    assert!(e
        .call_as("k_other", "withdraw_approval", json!({"id": id}))
        .is_err());
    assert!(e.srv.reject(id, "not needed").unwrap());
    assert!(e.call("withdraw_approval", json!({"id": id})).is_err());
    let mine = e.call("list_approvals", json!({})).unwrap();
    assert_eq!(mine["decided"][0]["reason"], "not needed");
    let id = e.ask_owner("add_tags", json!({"path": "Plan/A.md", "tags": "x"}));
    assert_eq!(
        e.call("withdraw_approval", json!({"id": id})).unwrap()["status"],
        "withdrawn"
    );
    assert!(matches!(
        e.srv.approve(id, "", false, "owner"),
        Ok(Decided::Closed)
    ));
}

#[test]
fn use_tool_is_no_way_around_and_other_keys_stay_as_they_were() {
    let e = env("around");
    let out = e
        .call(
            "use_tool",
            json!({"name": "save_memory", "arguments": {"path": "Plan/A.md", "content": "x"}}),
        )
        .unwrap();
    assert_eq!(out["waiting"], true);
    assert_eq!(e.text("Plan/A.md").unwrap(), "# A\n\none\n");
    // Not on the list: plainly read-only.
    e.srv
        .db()
        .write(|tx| memora_state::settings::set_ask_first(tx, "k_bot", false))
        .unwrap();
    let err = e
        .call("save_memory", json!({"path": "Plan/A.md", "content": "x"}))
        .unwrap_err();
    assert!(err.contains("'write' scope"), "{err}");
}
