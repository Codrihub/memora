//! Chat sessions: list, create, open, rename, compact, prune, delete, export and search,
//! plus the archived/fleeting flags those views share.

use super::*;

/// The preference that remembers, per chat, how many messages the owner has seen (on any
/// device): `{chat id: count}`. Kept out of the preferences the web app edits.
pub(super) const SEEN: &str = "seen";

pub(super) fn seen_map(store: &Store) -> Option<serde_json::Map<String, Value>> {
    store
        .prefs()
        .ok()?
        .get(SEEN)
        .and_then(Value::as_object)
        .cloned()
}

/// Archived chats (`{chat id: when}`): kept and searchable, out of the main chat list.
pub(super) const ARCHIVED: &str = "archived";

pub(super) fn archived_map(store: &Store) -> serde_json::Map<String, Value> {
    store
        .prefs()
        .ok()
        .and_then(|p| p.get(ARCHIVED).and_then(Value::as_object).cloned())
        .unwrap_or_default()
}

pub(super) fn set_archived(store: &Store, id: &str, on: bool) {
    let mut m = archived_map(store);
    if on {
        m.insert(id.to_string(), json!(memora_state::now()));
    } else if m.remove(id).is_none() {
        return;
    }
    let v = if m.is_empty() {
        Value::Null
    } else {
        Value::Object(m)
    };
    let _ = store.set_pref(ARCHIVED, &v);
}

/// Where chats were started (`{chat id: "note:<path>" | "board:<path>" | "folder:<path>"}`):
/// the note, board or folder the owner asked Mnemo from. A chat with none is a normal chat,
/// unless its scope names a note or folder (an @mnemo request, older chats).
pub(super) const ORIGINS: &str = "origins";

fn origins_map(store: &Store) -> serde_json::Map<String, Value> {
    store
        .prefs()
        .ok()
        .and_then(|p| p.get(ORIGINS).and_then(Value::as_object).cloned())
        .unwrap_or_default()
}

fn save_origins(store: &Store, m: serde_json::Map<String, Value>) {
    let v = if m.is_empty() {
        Value::Null
    } else {
        Value::Object(m)
    };
    let _ = store.set_pref(ORIGINS, &v);
}

/// A valid origin as sent by the web app: a kind and a vault path (no control characters, no
/// `..` part, not absolute).
pub(super) fn origin_ok(o: &str) -> bool {
    let Some((kind, path)) = o.split_once(':') else {
        return false;
    };
    matches!(kind, "note" | "board" | "folder")
        && !path.is_empty()
        && o.len() <= 1100
        && !path.starts_with('/')
        && !path.chars().any(char::is_control)
        && !path.split('/').any(|p| p == ".." || p == ".")
}

pub(super) fn set_origin(store: &Store, id: &str, origin: Option<&str>) {
    let mut m = origins_map(store);
    match origin {
        Some(o) => {
            m.insert(id.to_string(), json!(o));
        }
        None => {
            if m.remove(id).is_none() {
                return;
            }
        }
    }
    save_origins(store, m);
}

/// Where a chat came from: the origin stored for it, else its note or folder scope; `None`
/// for a normal chat.
pub(super) fn origin_of(
    origins: &serde_json::Map<String, Value>,
    id: &str,
    scope: &str,
) -> Option<String> {
    origins
        .get(id)
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| {
            (scope.starts_with("note:") || scope.starts_with("folder:")).then(|| scope.to_string())
        })
}

/// The chat as the web app shows it: the stored chat with its origin and archived flag.
pub(super) fn session_json(store: &Store, sess: &memora_state::assistant::Session) -> Value {
    let mut v = json!(sess);
    v["origin"] = json!(origin_of(&origins_map(store), &sess.id, &sess.scope));
    v["archived"] = json!(archived_map(store).contains_key(&sess.id));
    v
}

/// Origins follow their note or folder: `from` (a note, or a folder with everything in it) is
/// now at `to`.
pub(super) fn move_origins(store: &Store, from: &str, to: &str) {
    let mut m = origins_map(store);
    let mut changed = false;
    for v in m.values_mut() {
        let Some((kind, path)) = v.as_str().and_then(|o| o.split_once(':')) else {
            continue;
        };
        let new = if path == from {
            to.to_string()
        } else if let Some(rest) = path.strip_prefix(&format!("{from}/")) {
            format!("{to}/{rest}")
        } else {
            continue;
        };
        *v = json!(format!("{kind}:{new}"));
        changed = true;
    }
    if changed {
        save_origins(store, m);
    }
}

/// Fleeting chats (`{chat id: started}`): kept only while the owner is in them. They are left
/// out of the chat list, search and Mnemo's look-back tools, and deleted (with the images
/// sent in them) when the owner leaves, or after half an hour without activity.
pub(super) const FLEETING: &str = "fleeting";

pub(super) const FLEETING_IDLE: i64 = 30 * 60;

pub(super) fn fleeting_ids(store: &Store) -> BTreeSet<String> {
    store
        .prefs()
        .ok()
        .and_then(|p| p.get(FLEETING).and_then(Value::as_object).cloned())
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default()
}

/// Chats that are not in the owner's list, their search or Mnemo's look back: fleeting ones,
/// and what schedules wrote.
pub(super) fn hidden_ids(store: &Store) -> BTreeSet<String> {
    let mut ids = fleeting_ids(store);
    ids.extend(store.run_chats());
    ids
}

pub(super) fn set_fleeting(store: &Store, id: &str, on: bool) {
    let mut m = store
        .prefs()
        .ok()
        .and_then(|p| p.get(FLEETING).and_then(Value::as_object).cloned())
        .unwrap_or_default();
    if on {
        m.insert(id.to_string(), json!(memora_state::now()));
    } else if m.remove(id).is_none() {
        return;
    }
    let v = if m.is_empty() {
        Value::Null
    } else {
        Value::Object(m)
    };
    let _ = store.set_pref(FLEETING, &v);
}

/// Delete a chat with the images sent in it (a picture already placed in a note is a copy in
/// the vault and stays).
pub(super) fn drop_chat(st: &AppState, store: &Store, id: &str) -> bool {
    for up in live::queue_uploads(Some(id)) {
        uploads::remove(st, &up);
    }
    live::queue_clear(id);
    roles::forget_threads(id);
    plan::clear(store, id);
    agents::forget_chat(store, id);
    for m in store.messages(id).unwrap_or_default() {
        // Pictures Mnemo opened from the vault were staged copies; the vault keeps its own.
        if m.tool_name.as_deref() == Some(roles::GENERATE_IMAGE) {
            if let Some(up) = serde_json::from_str::<Value>(&m.content)
                .ok()
                .and_then(|v| v["upload"].as_str().map(str::to_string))
            {
                uploads::remove(st, &up);
            }
        }
        if m.tool_name.as_deref() == Some(VIEW_IMAGE) {
            if let Some(up) = serde_json::from_str::<Value>(&m.content)
                .ok()
                .and_then(|v| v["image"].as_str().map(str::to_string))
            {
                uploads::remove(st, &up);
            }
        }
        for a in m
            .meta
            .as_ref()
            .and_then(|v| v["attach"].as_array())
            .into_iter()
            .flatten()
        {
            if a["kind"] == "image" {
                if let Some(up) = a["path"].as_str() {
                    uploads::remove(st, up);
                }
            }
        }
    }
    set_fleeting(store, id, false);
    set_archived(store, id, false);
    set_origin(store, id, None);
    store.delete_session(id).unwrap_or(false)
}

/// Fleeting chats nobody is in any more: gone after FLEETING_IDLE without activity.
pub(super) fn sweep_fleeting(st: &AppState, store: &Store) {
    let ids = fleeting_ids(store);
    if ids.is_empty() {
        return;
    }
    let all = store.sessions().unwrap_or_default();
    let stale = memora_state::now() - FLEETING_IDLE;
    for id in ids {
        match all.iter().find(|x| x.id == id) {
            None => set_fleeting(store, &id, false),
            Some(x) if x.updated_at < stale && !live::running(&x.id) => {
                drop_chat(st, store, &id);
            }
            _ => {}
        }
    }
}

pub(super) async fn h_sessions(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> Response {
    if let Some(r) = browser_only(&key) {
        return r;
    }
    match store(&st) {
        Ok(s) => {
            sweep_fleeting(&st, s);
            let hidden = hidden_ids(s);
            let mut all = s.sessions().unwrap_or_default();
            all.retain(|x| !hidden.contains(&x.id));
            // First list after the update: everything there now counts as seen.
            let seen = seen_map(s).unwrap_or_else(|| {
                let m: serde_json::Map<String, Value> = all
                    .iter()
                    .map(|x| (x.id.clone(), json!(x.messages)))
                    .collect();
                let _ = s.set_pref(SEEN, &Value::Object(m.clone()));
                m
            });
            // `?about=<path>`: only the chats about that note or folder, newest first.
            if let Some(p) = q.get("about").map(|p| p.trim()).filter(|p| !p.is_empty()) {
                let ids = s.sessions_about(p).unwrap_or_default();
                all.retain(|x| ids.contains(&x.id));
                all.sort_by_key(|x| ids.iter().position(|i| i == &x.id));
            }
            let archived = archived_map(s);
            let origins = origins_map(s);
            let previews = s.previews().unwrap_or_default();
            let list: Vec<Value> = all
                .into_iter()
                .map(|x| {
                    let mut v = json!(x);
                    v["archived"] = json!(archived.contains_key(&x.id));
                    v["origin"] = json!(origin_of(&origins, &x.id, &x.scope));
                    // A line of the last message, so a chat is known by what was said.
                    if let Some((role, text)) = previews.get(&x.id) {
                        let flat: String = text
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" ")
                            .trim_start_matches(['#', '*', '>', '-', ' '])
                            .chars()
                            .take(120)
                            .collect();
                        v["preview"] = json!({"role": role, "text": flat});
                    }
                    v["running"] = json!(live::running(&x.id));
                    v["seen"] = json!(seen.get(&x.id).and_then(Value::as_i64).unwrap_or(0));
                    v
                })
                .collect();
            Json(json!({"sessions": list})).into_response()
        }
        Err(r) => r,
    }
}

/// The owner has seen a chat up to `messages`: unread counts agree on every device.
pub(super) async fn h_seen(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    UrlPath(id): UrlPath<String>,
    Json(b): Json<Value>,
) -> Response {
    if let Some(r) = browser_only(&key) {
        return r;
    }
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let store = match store(&st) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let Some(n) = b
        .get("messages")
        .and_then(Value::as_i64)
        .filter(|n| *n >= 0)
    else {
        return bad("messages is required");
    };
    let all = store.sessions().unwrap_or_default();
    let Some(chat) = all.iter().find(|x| x.id == id) else {
        return bad("no such chat");
    };
    let mut seen = seen_map(store).unwrap_or_default();
    // Never past what the chat holds, never back.
    let n = n.min(chat.messages);
    let had = seen.get(&id).and_then(Value::as_i64).unwrap_or(0);
    if n > had {
        seen.insert(id.clone(), json!(n));
        // Forget chats that are gone.
        seen.retain(|k, _| all.iter().any(|x| &x.id == k));
        if let Err(e) = store.set_pref(SEEN, &Value::Object(seen)) {
            return bad(&e);
        }
    }
    Json(json!({"ok": true, "seen": n.max(had)})).into_response()
}

pub(super) async fn h_session_new(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if let Some(r) = browser_only(&key) {
        return r;
    }
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let store = match store(&st) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let scope = s(&b, "scope").unwrap_or_else(|| "global".into());
    if !(scope == "global" || scope.starts_with("note:") || scope.starts_with("folder:"))
        || scope.len() > 1100
    {
        return bad("scope must be global, note:<path> or folder:<path>");
    }
    // Where it was started (the note, board or folder Mnemo was asked from), when given.
    let origin = match s(&b, "origin").filter(|o| !o.is_empty()) {
        Some(o) if origin_ok(&o) => Some(o),
        Some(_) => return bad("origin must be note:<path>, board:<path> or folder:<path>"),
        None => None,
    };
    let title = s(&b, "title")
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| "New chat".into());
    // Every chat remembers its model from the start, so changing the default later only
    // changes new chats.
    let model = s(&b, "model")
        .filter(|m| !m.is_empty())
        .or_else(|| {
            resolve_model(store, None, None)
                .ok()
                .map(|(p, m)| format!("{p}/{m}"))
        })
        .unwrap_or_default();
    let id = new_id();
    match store.create_session(
        &id,
        &title.chars().take(80).collect::<String>(),
        &scope,
        &model,
        memora_state::now(),
    ) {
        Ok(()) => {
            let fleeting = b.get("fleeting").and_then(Value::as_bool) == Some(true);
            if fleeting {
                set_fleeting(store, &id, true);
            }
            if origin.is_some() {
                set_origin(store, &id, origin.as_deref());
            }
            let sess = store
                .session(&id)
                .ok()
                .flatten()
                .map(|x| session_json(store, &x));
            Json(json!({"session": sess, "fleeting": fleeting})).into_response()
        }
        Err(e) => bad(&e),
    }
}

pub(super) async fn h_session(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    UrlPath(id): UrlPath<String>,
) -> Response {
    if let Some(r) = browser_only(&key) {
        return r;
    }
    let store = match store(&st) {
        Ok(s) => s,
        Err(r) => return r,
    };
    match store.session(&id) {
        Ok(Some(sess)) => {
            let messages = for_browser(store, &id);
            if sess.model.is_empty() {
                if let Some(m) = messages
                    .iter()
                    .rev()
                    .filter(|m| m.role == "assistant")
                    .find_map(|m| m.meta.as_ref()?["model"].as_str().map(str::to_string))
                    .filter(|m| m.contains('/'))
                {
                    let _ = store.update_session(&id, None, Some(&m), None, None);
                }
            }
            let st2 = st.clone();
            let context = crate::blocking(move || session_context(&st2, store, &sess.id))
                .await
                .unwrap_or(Value::Null);
            let sess = store
                .session(&id)
                .ok()
                .flatten()
                .map(|x| session_json(store, &x));
            let running = live::running(&id);
            let fleeting = fleeting_ids(store).contains(&id);
            let queue = live::queue_json(&id);
            let plan = plan::get(store, &id);
            let agents = agents::panel_json(store, &id);
            Json(json!({"session": sess, "messages": messages, "context": context, "running": running, "fleeting": fleeting, "queue": queue, "plan": plan, "agents": agents}))
                .into_response()
        }
        _ => fail(StatusCode::NOT_FOUND, "chat not found"),
    }
}

/// A chat's messages as the browser gets them: a reply's own blocks (sealed thinking, kept to
/// send back to its provider) stay here.
pub(super) fn for_browser(store: &Store, id: &str) -> Vec<Message> {
    let mut messages = store.messages(id).unwrap_or_default();
    for m in &mut messages {
        if let Some(meta) = m.meta.as_mut().and_then(Value::as_object_mut) {
            meta.remove("raw");
        }
    }
    messages
}

/// The chat's memory for the model it would use now (`None` without a usable model).
pub(super) fn session_context(st: &AppState, store: &Store, id: &str) -> Option<Value> {
    let sess = store.session(id).ok().flatten()?;
    let (p, m) = resolve_model(
        store,
        None,
        Some(sess.model.as_str()).filter(|m| !m.is_empty()),
    )
    .ok()?;
    let stp = setup(st, store, id, &sess.scope, &p, &m);
    Some(context_json(store, id, &stp, &format!("{p}/{m}")))
}

/// `POST /api/assistant/sessions/{id}/compact`: fold the older turns into a summary now.
pub(super) async fn h_compact(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    UrlPath(id): UrlPath<String>,
) -> Response {
    if let Some(r) = browser_only(&key) {
        return r;
    }
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let store = match store(&st) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let Some(sess) = store.session(&id).ok().flatten() else {
        return fail(StatusCode::NOT_FOUND, "chat not found");
    };
    let (provider, model) = match resolve_model(
        store,
        None,
        Some(sess.model.as_str()).filter(|m| !m.is_empty()),
    ) {
        Ok(x) => x,
        Err(e) => return bad(&e),
    };
    let ep = match endpoint(&st, store, &provider) {
        Ok(e) => e,
        Err(e) => return bad(&e),
    };
    if !claim(&id) {
        return fail(
            StatusCode::CONFLICT,
            "Mnemo is still answering in this chat",
        );
    }
    let (st2, id2) = (st.clone(), id.clone());
    let res = crate::blocking(move || {
        let stp = setup(&st2, store, &id2, &sess.scope, &provider, &model);
        let r = compact(store, &id2, &provider, &model, &ep, &stp, true, &mut |_| {
            true
        });
        let ctx = context_json(store, &id2, &stp, &format!("{provider}/{model}"));
        r.map(|x| (x, ctx))
    })
    .await;
    unclaim(&id);
    // A message sent or queued while compacting goes now.
    if live::queued(&id) {
        let (st2, id2, who) = (st.clone(), id.clone(), on_behalf(&st, &headers));
        crate::blocking(move || kick(&st2, store, &id2, who, false, false)).await;
    }
    match res {
        Ok((Some((n, t, summary)), ctx)) => {
            live::notify(&id, &json!({"type": "compacted"}));
            Json(json!({"ok": true, "messages": n, "tokens": t, "summary": summary, "context": ctx}))
                .into_response()
        }
        Ok((None, ctx)) => Json(json!({"ok": false, "reason": "There is nothing older to compact yet.", "context": ctx})).into_response(),
        Err(e) => bad(&format!("could not compact the chat: {e}")),
    }
}

pub(super) async fn h_session_set(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    UrlPath(id): UrlPath<String>,
    Json(b): Json<Value>,
) -> Response {
    if let Some(r) = browser_only(&key) {
        return r;
    }
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let store = match store(&st) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let title = s(&b, "title")
        .filter(|t| !t.is_empty())
        .map(|t| t.chars().take(80).collect::<String>());
    let model = s(&b, "model");
    let pinned = b.get("pinned").and_then(Value::as_bool);
    let archived = b.get("archived").and_then(Value::as_bool);
    if store.session(&id).ok().flatten().is_none() {
        return fail(StatusCode::NOT_FOUND, "chat not found");
    }
    if let Some(a) = archived {
        set_archived(store, &id, a);
    }
    let changed = if title.is_none() && model.is_none() && pinned.is_none() {
        Ok(true)
    } else {
        store.update_session(&id, title.as_deref(), model.as_deref(), pinned, None)
    };
    match changed {
        Ok(true) => match store.session(&id).ok().flatten() {
            Some(x) => Json(json!({"session": session_json(store, &x)})).into_response(),
            None => fail(StatusCode::NOT_FOUND, "chat not found"),
        },
        Ok(false) => fail(StatusCode::NOT_FOUND, "chat not found"),
        Err(e) => bad(&e),
    }
}

/// Delete many chats at once: `{ids}` (the ones picked), `{older_than_days}` (not touched for
/// that long) or `{all: true}`; `keep_pinned` (default true) spares pinned chats when deleting
/// by age or all. A chat answering right now is left alone. `{deleted, skipped}`.
pub(super) async fn h_prune(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    if let Some(r) = browser_only(&key) {
        return r;
    }
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    let store = match store(&st) {
        Ok(s) => s,
        Err(r) => return r,
    };
    // What schedules wrote goes with its schedule, not from here.
    let runs = store.run_chats();
    let mut all = store.sessions().unwrap_or_default();
    all.retain(|x| !runs.contains(&x.id));
    let keep_pinned = b
        .get("keep_pinned")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let picked: Vec<&memora_state::assistant::Session> =
        if let Some(ids) = b.get("ids").and_then(Value::as_array) {
            let ids: BTreeSet<&str> = ids.iter().filter_map(Value::as_str).collect();
            all.iter().filter(|x| ids.contains(x.id.as_str())).collect()
        } else if let Some(days) = b.get("older_than_days").and_then(Value::as_i64) {
            if !(1..=3650).contains(&days) {
                return bad("older_than_days is 1 to 3650");
            }
            let before = memora_state::now() - days * 86_400;
            all.iter()
                .filter(|x| x.updated_at < before && !(keep_pinned && x.pinned))
                .collect()
        } else if b.get("all").and_then(Value::as_bool) == Some(true) {
            all.iter().filter(|x| !(keep_pinned && x.pinned)).collect()
        } else {
            return bad("send ids, older_than_days or all");
        };
    let (mut deleted, mut skipped) = (0, 0);
    for x in picked {
        if live::running(&x.id) {
            skipped += 1;
        } else if drop_chat(&st, store, &x.id) {
            deleted += 1;
        }
    }
    Json(json!({"deleted": deleted, "skipped": skipped})).into_response()
}

pub(super) async fn h_session_delete(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    headers: HeaderMap,
    UrlPath(id): UrlPath<String>,
) -> Response {
    if let Some(r) = browser_only(&key) {
        return r;
    }
    if !csrf_ok(&headers) {
        return csrf_fail();
    }
    match store(&st) {
        Ok(s) => Json(json!({"ok": drop_chat(&st, s, &id)})).into_response(),
        Err(r) => r,
    }
}

/// A chat as Markdown: what the owner asked, what Mnemo did (its steps) and answered.
pub(super) fn chat_markdown(store: &Store, id: &str) -> Result<(String, String), String> {
    let sess = store.session(id)?.ok_or("chat not found")?;
    let msgs = store.messages(id)?;
    let model = msgs
        .iter()
        .rev()
        .find_map(|m| {
            m.meta
                .as_ref()
                .and_then(|v| v["model"].as_str().map(str::to_string))
        })
        .unwrap_or_else(|| sess.model.clone());
    let about = match sess.scope.split_once(':') {
        Some(("note", p)) => format!("about the note {p}"),
        Some(("folder", p)) => format!("about the folder {p}"),
        _ => "about the whole vault".into(),
    };
    let mut md = format!(
        "# {}\n\n*{NAME} chat {about} · started {} · model {}*\n",
        sess.title,
        stamp(sess.created_at),
        if model.is_empty() { "-" } else { &model }
    );
    let mut steps: Vec<String> = Vec::new();
    let mut said = String::new();
    let mut at = 0i64;
    let flush = |md: &mut String, steps: &mut Vec<String>, said: &mut String, at: i64| {
        if steps.is_empty() && said.trim().is_empty() {
            return;
        }
        md.push_str(&format!("\n**{NAME}** · {}\n\n", stamp(at)));
        if !steps.is_empty() {
            md.push_str(&format!("> Steps: {}\n\n", steps.join(" · ")));
        }
        if !said.trim().is_empty() {
            md.push_str(said.trim());
            md.push('\n');
        }
        steps.clear();
        said.clear();
    };
    for m in &msgs {
        match m.role.as_str() {
            "user" => {
                flush(&mut md, &mut steps, &mut said, at);
                md.push_str(&format!(
                    "\n---\n\n**You** · {}\n\n{}\n",
                    stamp(m.created_at),
                    m.content.trim()
                ));
                let att: Vec<&str> = m
                    .meta
                    .as_ref()
                    .and_then(|v| v["attach"].as_array())
                    .into_iter()
                    .flatten()
                    .filter_map(|a| a["title"].as_str().or(a["path"].as_str()))
                    .collect();
                if !att.is_empty() {
                    md.push_str(&format!("\n*Attached: {}*\n", att.join(", ")));
                }
            }
            "assistant" if is_compact(m) => {
                flush(&mut md, &mut steps, &mut said, at);
                md.push_str(&format!(
                    "\n> *Older messages were compacted into this summary:*\n> {}\n",
                    m.content.trim().replace('\n', "\n> ")
                ));
            }
            "assistant" => {
                at = m.created_at;
                if let Some(e) = m.meta.as_ref().and_then(|v| v["error"].as_str()) {
                    said.push_str(&format!("\n*Did not answer: {e}*\n"));
                }
                if !m.content.trim().is_empty() {
                    said.push_str(&format!("\n{}\n", m.content.trim()));
                }
            }
            _ if m.tool_name.as_deref() == Some(SHOW_ITEMS) => {
                let items: Vec<String> = serde_json::from_str::<Value>(&m.content)
                    .ok()
                    .and_then(|v| v["shown"].as_array().cloned())
                    .unwrap_or_default()
                    .iter()
                    .map(|i| match i["kind"].as_str() {
                        Some("note") => format!(
                            "[[{}]]",
                            i["path"].as_str().unwrap_or("").trim_end_matches(".md")
                        ),
                        Some("image") => format!("![[{}]]", i["path"].as_str().unwrap_or("")),
                        Some("folder") => format!("folder `{}`", i["path"].as_str().unwrap_or("")),
                        _ => "the vault".to_string(),
                    })
                    .collect();
                if !items.is_empty() {
                    said.push_str(&format!("\n*Shown:* {}\n", items.join(", ")));
                }
            }
            _ => {
                let line = m
                    .meta
                    .as_ref()
                    .and_then(|v| v["summary"].as_str())
                    .unwrap_or("");
                let name = m.tool_name.as_deref().unwrap_or("tool");
                steps.push(if line.is_empty() {
                    name.to_string()
                } else {
                    format!("{name} ({})", clip(line, 60))
                });
            }
        }
    }
    flush(&mut md, &mut steps, &mut said, at);
    Ok((sess.title, md))
}

/// `GET /api/assistant/sessions/{id}/export` -> the chat as a Markdown file.
/// `GET /api/assistant/sessions/{id}/last` -> `{role, text, at}`: the last message with text, for
/// a look at a chat without opening it. It does not count as seen.
pub(super) async fn h_last(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    UrlPath(id): UrlPath<String>,
) -> Response {
    if let Some(r) = browser_only(&key) {
        return r;
    }
    let store = match store(&st) {
        Ok(s) => s,
        Err(r) => return r,
    };
    match store.last_words(&id) {
        Ok(Some((role, text, at))) => {
            Json(json!({"role": role, "text": text, "at": at})).into_response()
        }
        Ok(None) => Json(json!({"role": "", "text": "", "at": 0})).into_response(),
        Err(e) => bad(&e.to_string()),
    }
}

pub(super) async fn h_export(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    UrlPath(id): UrlPath<String>,
) -> Response {
    if let Some(r) = browser_only(&key) {
        return r;
    }
    let store = match store(&st) {
        Ok(s) => s,
        Err(r) => return r,
    };
    match chat_markdown(store, &id) {
        Ok((title, md)) => {
            let name: String = title
                .chars()
                .map(|c| {
                    if c.is_alphanumeric() || c == ' ' || c == '-' {
                        c
                    } else {
                        ' '
                    }
                })
                .collect::<String>()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join("-");
            let name = if name.is_empty() {
                "mnemo-chat".to_string()
            } else {
                name.chars().take(60).collect()
            };
            (
                [
                    (
                        axum::http::header::CONTENT_TYPE,
                        "text/markdown; charset=utf-8".to_string(),
                    ),
                    (
                        axum::http::header::CONTENT_DISPOSITION,
                        format!("attachment; filename=\"{}.md\"", name.replace('"', "")),
                    ),
                ],
                md,
            )
                .into_response()
        }
        Err(e) => fail(StatusCode::NOT_FOUND, &e),
    }
}

/// `GET /api/assistant/search?q=&limit=` -> `{query, hits: [{chat, title, scope, message_id, role, snippet, at}]}`.
pub(super) async fn h_search(
    State(st): State<AppState>,
    key: Option<Extension<ApiKeyCaller>>,
    req: axum::extract::Request,
) -> Response {
    if let Some(r) = browser_only(&key) {
        return r;
    }
    let store = match store(&st) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let q = crate::query_value(req.uri(), "q").unwrap_or_default();
    let limit = crate::query_value(req.uri(), "limit")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(60);
    match search_json(store, q.trim(), limit, None) {
        Ok(v) => Json(v).into_response(),
        Err(e) => fail(StatusCode::INTERNAL_SERVER_ERROR, &e),
    }
}

#[cfg(test)]
mod origin_tests {
    use super::*;

    #[test]
    fn origins_are_checked_kept_and_follow_their_note() {
        assert!(origin_ok("note:Work/Plan.md"));
        assert!(origin_ok("board:Boards/Sprint.md"));
        assert!(origin_ok("folder:Work"));
        for bad in [
            "global",
            "note:",
            "page:x.md",
            "note:/etc/x",
            "note:a/../b.md",
            "note:a\u{7}b",
        ] {
            assert!(!origin_ok(bad), "{bad}");
        }
        let store = Store::open_memory().unwrap();
        store
            .create_session("a", "New chat", "global", "", 1)
            .unwrap();
        store
            .create_session("b", "@mnemo · Plan", "note:Work/Plan.md", "", 1)
            .unwrap();
        store
            .create_session("c", "New chat", "global", "", 1)
            .unwrap();
        set_origin(&store, "a", Some("board:Work/Sprint.md"));
        let m = origins_map(&store);
        assert_eq!(
            origin_of(&m, "a", "global").as_deref(),
            Some("board:Work/Sprint.md")
        );
        assert_eq!(
            origin_of(&m, "b", "note:Work/Plan.md").as_deref(),
            Some("note:Work/Plan.md"),
            "older chats: the scope tells"
        );
        assert_eq!(origin_of(&m, "c", "global"), None, "a normal chat");
        move_origins(&store, "Work", "Archive/Work");
        let m = origins_map(&store);
        assert_eq!(
            origin_of(&m, "a", "global").as_deref(),
            Some("board:Archive/Work/Sprint.md")
        );
        set_origin(&store, "a", None);
        assert!(origins_map(&store).is_empty());
        assert!(store
            .prefs()
            .unwrap()
            .get(ORIGINS)
            .is_none_or(Value::is_null));
    }
}
