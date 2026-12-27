//! What an app wants to be sent. Most programs take the whole JSON; chat and push services each
//! read fields of their own, and some refuse what they do not know. The owner picks the app, and
//! its message is made here, from the same words.

use serde_json::{json, Map, Value};

/// Pushover cuts a message at 1024 characters.
const PUSH_MAX: usize = 1000;

/// The address and the JSON for `app`, made from the full message `all`. Whom it is for may stand
/// in the address (`?chatId=`) and moves into the JSON where the app reads it there.
pub(crate) fn dress(app: &str, address: &str, all: Value, link: Option<&str>) -> (String, Value) {
    let same = address.to_string();
    let text = all["message"].clone();
    let title = all["title"].clone();
    match app {
        "telegram" => (
            same,
            json!({"text": text, "link_preview_options": {"is_disabled": true}}),
        ),
        "discord" => (
            same,
            json!({"content": text, "allowed_mentions": {"parse": []}}),
        ),
        "slack" | "googlechat" | "mattermost" | "rocketchat" => (same, json!({"text": text})),
        "teams" => (same, card(text.as_str().unwrap_or(""), link)),
        "whatsapp" => {
            let (address, mut b) = lift(address, &["session", "chatId"]);
            b.insert("text".into(), text);
            b.insert("linkPreview".into(), json!(false));
            (address, Value::Object(b))
        }
        "gotify" => {
            let mut b = json!({"title": title, "message": text});
            if let Some(l) = link {
                b["extras"] = json!({"client::notification": {"click": {"url": l}}});
            }
            (same, b)
        }
        "pushover" => {
            let (address, mut b) = lift(address, &["token", "user"]);
            let short: String = text.as_str().unwrap_or("").chars().take(PUSH_MAX).collect();
            b.insert("title".into(), title);
            b.insert("message".into(), json!(short));
            if let Some(l) = link {
                b.insert("url".into(), json!(l));
            }
            (address, Value::Object(b))
        }
        _ => (same, all),
    }
}

/// Take `names` out of the query of `address`, as the start of the JSON. One that is not there
/// shows as `…`, which only a preview has.
fn lift(address: &str, names: &[&str]) -> (String, Map<String, Value>) {
    let mut out = Map::new();
    let Ok(mut u) = url::Url::parse(address) else {
        return (address.to_string(), out);
    };
    let (mine, rest): (Vec<_>, Vec<_>) = u
        .query_pairs()
        .into_owned()
        .partition(|(k, _)| names.contains(&k.as_str()));
    for n in names {
        let v = mine.iter().find(|(k, _)| k == n).map(|(_, v)| v.as_str());
        out.insert((*n).into(), json!(v.unwrap_or("…")));
    }
    u.set_query(None);
    if !rest.is_empty() {
        u.query_pairs_mut().extend_pairs(rest);
    }
    (u.into(), out)
}

/// A card for Teams: its workflows post nothing else.
fn card(text: &str, link: Option<&str>) -> Value {
    // One line break is a space there.
    let text = text.replace('\n', "\n\n");
    let mut content = json!({
        "$schema": "http://adaptivecards.io/schemas/adaptive-card.json",
        "type": "AdaptiveCard",
        "version": "1.2",
        "body": [{"type": "TextBlock", "text": text, "wrap": true}],
    });
    if let Some(l) = link {
        content["actions"] =
            json!([{"type": "Action.OpenUrl", "title": "Open in Memora", "url": l}]);
    }
    json!({
        "type": "message",
        "attachments": [{
            "contentType": "application/vnd.microsoft.card.adaptive",
            "contentUrl": null,
            "content": content,
        }],
    })
}

/// What a refusal means at `app`, when its documentation says.
pub(crate) fn refused(app: &str, code: u16) -> Option<&'static str> {
    Some(match (app, code) {
        ("telegram", 401 | 404) => "the bot token is wrong",
        ("telegram", 400 | 403) => {
            "the chat was not found: check the chat ID, and send your bot a message first"
        }
        ("whatsapp" | "gotify", 401 | 403) => "the key is wrong",
        ("whatsapp", 422) => "the session is not running, or the number is wrong",
        ("pushover", 400) => "the app token or the user key is wrong",
        ("discord" | "slack" | "mattermost" | "googlechat" | "rocketchat", 400 | 403 | 404) => {
            "this webhook is no longer there, or its address is not complete"
        }
        ("n8n", 404) => "the workflow is off, or the address is not the production one",
        ("ntfy", 401 | 403) => "this topic needs an access token",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> Value {
        json!({"type": "note.created", "title": "Memora", "message": "New note: A\nInbox",
            "text": "x", "content": "x", "data": {"count": 1}})
    }

    #[test]
    fn a_program_gets_everything_and_a_chat_only_the_words() {
        let u = "https://a.example.com/x?y=1";
        assert_eq!(dress("", u, all(), None), (u.to_string(), all()));
        assert_eq!(dress("n8n", u, all(), None).1, all());
        for app in ["slack", "mattermost", "googlechat", "rocketchat"] {
            assert_eq!(
                dress(app, u, all(), None).1,
                json!({"text": "New note: A\nInbox"})
            );
        }
        assert_eq!(
            dress("discord", u, all(), None).1["content"],
            "New note: A\nInbox"
        );
        let t = dress("teams", u, all(), Some("https://m.example.com/n")).1;
        let c = &t["attachments"][0]["content"];
        assert_eq!(c["body"][0]["text"], "New note: A\n\nInbox");
        assert_eq!(c["actions"][0]["url"], "https://m.example.com/n");
    }

    #[test]
    fn whom_it_is_for_moves_from_the_address_into_the_message() {
        let (u, b) = dress(
            "whatsapp",
            "https://w.example.com/api/sendText?session=default&chatId=62812%40c.us&k=1",
            all(),
            None,
        );
        assert_eq!(u, "https://w.example.com/api/sendText?k=1");
        assert_eq!(b["chatId"], "62812@c.us");
        assert_eq!(b["session"], "default");
        assert_eq!(b["text"], "New note: A\nInbox");
        let mut long = all();
        long["message"] = json!("ä".repeat(1900));
        let (u, b) = dress(
            "pushover",
            "https://api.pushover.net/1/messages.json?token=T&user=U",
            long,
            Some("https://m.example.com/n"),
        );
        assert_eq!(u, "https://api.pushover.net/1/messages.json");
        assert_eq!((&b["token"], &b["user"]), (&json!("T"), &json!("U")));
        assert_eq!(b["message"].as_str().unwrap().chars().count(), PUSH_MAX);
        assert_eq!(b["url"], "https://m.example.com/n");
        // Nothing is made up when a part is missing.
        assert_eq!(
            dress("pushover", "https://a.example.com/", all(), None).1["user"],
            "…"
        );
    }
}
