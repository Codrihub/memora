//! Where a webhook goes, as in the web interface (`web/src/views/webhook-apps.ts`): each app asks
//! for the parts of its address that differ, checks them and shows the address they make.

use super::jobs::{choose, line};

use anyhow::Result;
use console::style;
use dialoguer::theme::ColorfulTheme;
use dialoguer::Password;
use serde_json::{json, Value};

struct Part {
    key: &'static str,
    label: &'static str,
    help: &'static str,
    /// Filled in from the start.
    usual: &'static str,
    ok: fn(&str) -> bool,
    bad: &'static str,
    /// Sent as this header, and no part of the address.
    header: Option<&'static str>,
}

struct App {
    id: &'static str,
    name: &'static str,
    /// Fixed text, and `{key}` where a part goes.
    address: &'static str,
    parts: &'static [Part],
}

const fn part(
    key: &'static str,
    label: &'static str,
    help: &'static str,
    ok: fn(&str) -> bool,
    bad: &'static str,
) -> Part {
    Part {
        key,
        label,
        help,
        usual: "",
        ok,
        bad,
        header: None,
    }
}

/// (host, path with the query) of a web address.
fn split(v: &str) -> Option<(&str, &str)> {
    let rest = v
        .strip_prefix("https://")
        .or_else(|| v.strip_prefix("http://"))?;
    let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let fine = !host.is_empty() && !host.contains(['@', '?', '#']);
    fine.then_some((host.split(':').next().unwrap_or(host), path))
}

fn at(v: &str, host: &str, path: &str) -> bool {
    split(v).is_some_and(|(h, p)| {
        let under = h == host || h.strip_suffix(host).is_some_and(|x| x.ends_with('.'));
        under && p.starts_with(path) && p.len() > path.len()
    })
}

fn word(v: &str, min: usize) -> bool {
    v.len() >= min
        && v.bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
}

fn is_server(v: &str) -> bool {
    split(v).is_some_and(|(_, p)| p.is_empty())
}
fn is_token(v: &str) -> bool {
    v.split_once(':')
        .is_some_and(|(n, t)| n.len() > 4 && n.bytes().all(|c| c.is_ascii_digit()) && word(t, 30))
}
fn is_chat(v: &str) -> bool {
    let n = v.strip_prefix('-').unwrap_or(v);
    (n.len() > 2 && n.bytes().all(|c| c.is_ascii_digit()))
        || v.strip_prefix('@').is_some_and(|x| word(x, 4))
}
fn is_number(v: &str) -> bool {
    v.split_once('@').is_some_and(|(n, at)| {
        let digits = n.bytes().all(|c| c.is_ascii_digit() || c == b'-');
        digits && n.len() > 6 && matches!(at, "c.us" | "lid" | "g.us" | "newsletter")
    })
}
fn is_key30(v: &str) -> bool {
    v.len() == 30 && v.bytes().all(|c| c.is_ascii_alphanumeric())
}
fn is_workflow(v: &str) -> bool {
    let there = at(v, "logic.azure.com", "/") || at(v, "api.powerplatform.com", "/");
    there && v.contains("/workflows/")
}
fn is_space(v: &str) -> bool {
    at(v, "chat.googleapis.com", "/v1/spaces/") && v.contains("key=") && v.contains("token=")
}
fn is_flow(v: &str) -> bool {
    split(v).is_some_and(|(_, p)| p.len() > 1) && !v.contains("/webhook-test/")
}

const SERVER: Part = part(
    "server",
    "Server",
    "The address you open it with, without what follows",
    is_server,
    "Only the address of the server, such as https://chat.example.com",
);
const NOT_THERE: &str = "This is not the address of a webhook there";

const fn whole(help: &'static str, ok: fn(&str) -> bool, bad: &'static str) -> Part {
    part("url", "Address", help, ok, bad)
}

const APPS: [App; 17] = [
    App {
        id: "telegram",
        name: "Telegram",
        address: "https://api.telegram.org/bot{token}/sendMessage?chat_id={chat}",
        parts: &[
            part(
                "token",
                "Bot token",
                "Write to @BotFather in the app, send /newbot and follow it",
                is_token,
                "A bot token is a number, a colon and a long text",
            ),
            part(
                "chat",
                "Chat ID",
                "Send your bot a message, open https://api.telegram.org/bot<token>/getUpdates \
                 and copy the number after \"chat\":{\"id\":",
                is_chat,
                "A number, with a minus sign for groups, or the @name of a channel",
            ),
        ],
    },
    App {
        id: "whatsapp",
        name: "WhatsApp (through a WAHA gateway of yours)",
        address: "{server}/api/sendText?session={session}&chatId={number}",
        parts: &[
            SERVER,
            Part {
                usual: "default",
                ..part(
                    "session",
                    "Session",
                    "The session that sends",
                    |v| word(v, 1),
                    "Letters, digits, - and _",
                )
            },
            part(
                "number",
                "Number or group",
                "A phone number with its country code, or the ID of a group (…@g.us)",
                is_number,
                "A number with its country code, such as 628123456789, or the ID of a group",
            ),
            Part {
                header: Some("X-Api-Key"),
                ..part(
                    "key",
                    "API key",
                    "The key the gateway was started with",
                    |v| !v.is_empty(),
                    "It is missing",
                )
            },
        ],
    },
    App {
        id: "discord",
        name: "Discord",
        address: "{url}",
        parts: &[whole(
            "In the settings of the channel: Integrations, Webhooks, New Webhook",
            |v| at(v, "discord.com", "/api/") && v.contains("/webhooks/"),
            NOT_THERE,
        )],
    },
    App {
        id: "slack",
        name: "Slack",
        address: "{url}",
        parts: &[whole(
            "An app with Incoming Webhooks switched on, added to a channel",
            |v| at(v, "hooks.slack.com", "/"),
            NOT_THERE,
        )],
    },
    App {
        id: "teams",
        name: "Microsoft Teams",
        address: "{url}",
        parts: &[whole(
            "In Workflows, the template Send webhook alerts to a channel (or to a chat)",
            is_workflow,
            "This is not the address of a workflow",
        )],
    },
    App {
        id: "googlechat",
        name: "Google Chat",
        address: "{url}",
        parts: &[whole(
            "On a computer, in the menu of the space: Apps & integrations, Add webhooks",
            is_space,
            "Copy the whole link: it has a key and a token at its end",
        )],
    },
    App {
        id: "mattermost",
        name: "Mattermost",
        address: "{url}",
        parts: &[whole(
            "Product menu, Integrations, Incoming Webhooks, Add",
            |v| split(v).is_some_and(|(_, p)| p.contains("/hooks/")),
            NOT_THERE,
        )],
    },
    App {
        id: "rocketchat",
        name: "Rocket.Chat",
        address: "{url}",
        parts: &[whole(
            "Manage, Workspace, Integrations, New, Incoming",
            |v| split(v).is_some_and(|(_, p)| p.contains("/hooks/")),
            NOT_THERE,
        )],
    },
    App {
        id: "ntfy",
        name: "ntfy",
        address: "{server}/{topic}",
        parts: &[
            Part {
                usual: "https://ntfy.sh",
                ..SERVER
            },
            part(
                "topic",
                "Topic",
                "As good as a password, so make it long and random; subscribe to the same in the app",
                |v| word(v, 1) && v.len() <= 64,
                "Up to 64 letters, digits, - and _",
            ),
        ],
    },
    App {
        id: "gotify",
        name: "Gotify",
        address: "{server}/message",
        parts: &[
            SERVER,
            Part {
                header: Some("X-Gotify-Key"),
                ..part(
                    "key",
                    "App token",
                    "Apps, Create application: it shows the token once",
                    |v| v.len() >= 8,
                    "This is too short for a token",
                )
            },
        ],
    },
    App {
        id: "pushover",
        name: "Pushover",
        address: "https://api.pushover.net/1/messages.json?token={token}&user={user}",
        parts: &[
            part(
                "user",
                "User key",
                "On the first page after you sign in there",
                is_key30,
                "It has exactly 30 letters and digits",
            ),
            part(
                "token",
                "App token",
                "Create an application there",
                is_key30,
                "It has exactly 30 letters and digits",
            ),
        ],
    },
    App {
        id: "homeassistant",
        name: "Home Assistant",
        address: "{server}/api/webhook/{id}",
        parts: &[
            SERVER,
            part(
                "id",
                "Webhook ID",
                "From the Webhook trigger of your automation; allow POST there",
                |v| word(v, 1),
                "Only the ID, without the address before it",
            ),
        ],
    },
    App {
        id: "n8n",
        name: "n8n",
        address: "{url}",
        parts: &[whole(
            "The Production URL of a Webhook node that takes POST",
            is_flow,
            "Copy the Production URL; the one with webhook-test works only while you look at it",
        )],
    },
    App {
        id: "make",
        name: "Make",
        address: "{url}",
        parts: &[whole(
            "The module Webhooks, Custom webhook",
            |v| at(v, "make.com", "/"),
            NOT_THERE,
        )],
    },
    App {
        id: "zapier",
        name: "Zapier",
        address: "{url}",
        parts: &[whole(
            "Webhooks by Zapier with Catch Hook as the trigger",
            |v| at(v, "hooks.zapier.com", "/hooks/"),
            NOT_THERE,
        )],
    },
    App {
        id: "ifttt",
        name: "IFTTT",
        address: "https://maker.ifttt.com/trigger/{event}/json/with/key/{key}",
        parts: &[
            part(
                "event",
                "Event name",
                "As in the trigger Receive a web request with a JSON payload",
                |v| word(v, 1),
                "Letters, digits and _",
            ),
            part(
                "key",
                "Your key",
                "On the Webhooks service page, under Documentation",
                |v| word(v, 10),
                "This is too short for a key",
            ),
        ],
    },
    App {
        id: "any",
        name: "Any app",
        address: "{url}",
        parts: &[whole(
            "Any address that takes a POST with JSON",
            |v| split(v).is_some(),
            "A web address starts with https://",
        )],
    },
];

pub(super) fn name_of(id: &str) -> Option<&'static str> {
    let a = APPS.iter().find(|a| a.id == id && a.id != "any")?;
    a.name.split(" (").next()
}

/// What never belongs to a part is taken off, and a phone number becomes the ID of its chat.
fn tidy(key: &str, raw: &str) -> String {
    let mut v: String = raw.split_whitespace().collect();
    match key {
        "server" if !v.is_empty() => {
            if !v.contains("://") {
                v.insert_str(0, "https://");
            }
            v.trim_end_matches('/').to_string()
        }
        "token" => match v.strip_prefix("bot") {
            Some(t) if t.starts_with(|c: char| c.is_ascii_digit()) => t.to_string(),
            _ => v,
        },
        "number" if !v.contains('@') => {
            v.retain(|c| !matches!(c, '+' | '-' | '(' | ')' | '.'));
            let phone = (7..=20).contains(&v.len()) && v.bytes().all(|c| c.is_ascii_digit());
            if phone {
                v.push_str("@c.us");
            }
            v
        }
        _ => v,
    }
}

/// Ask for the app and the parts of its address: `{app, url, headers}`, or `None` to go back.
pub(super) fn ask(theme: &ColorfulTheme) -> Result<Option<Value>> {
    let mut names: Vec<&str> = APPS.iter().map(|a| a.name).collect();
    names.push("Back");
    let Some(i) = choose(theme, "App", &names)?.filter(|i| *i < APPS.len()) else {
        return Ok(None);
    };
    let app = &APPS[i];
    let mut address = app.address.to_string();
    let mut headers = Vec::new();
    for p in app.parts {
        println!("  {}", style(p.help).dim());
        let v = loop {
            let typed = if p.header.is_some() {
                Password::with_theme(theme)
                    .with_prompt(format!("{} (empty = back)", p.label))
                    .allow_empty_password(true)
                    .interact()?
            } else {
                line(theme, &format!("{} (empty = back)", p.label), p.usual, true)?
            };
            let v = tidy(p.key, &typed);
            if v.is_empty() {
                return Ok(None);
            }
            if (p.ok)(&v) {
                break v;
            }
            println!("  {} {}", style("!").yellow().bold(), p.bad);
        };
        match p.header {
            Some(name) => headers.push(json!({"name": name, "value": v})),
            None => address = address.replace(&format!("{{{}}}", p.key), &v),
        }
    }
    println!("  {} {address}", style("Goes to:").bold());
    Ok(Some(
        json!({"app": app.id, "url": address, "headers": headers}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slips_are_put_right_and_the_rest_is_refused() {
        assert_eq!(
            tidy("server", " push.example.com/ "),
            "https://push.example.com"
        );
        assert_eq!(tidy("number", "+62 812-3456-789"), "628123456789@c.us");
        assert_eq!(tidy("number", "123-456@g.us"), "123-456@g.us");
        let token = format!("123456789:{}", "A".repeat(35));
        assert_eq!(tidy("token", &format!("bot{token}")), token);
        assert!(is_token(&token) && !is_token("123"));
        assert!(is_chat("-100123") && is_chat("@channel") && !is_chat("me"));
        assert!(is_server("http://10.0.0.2:3000") && !is_server("https://a.example.com/x"));
        assert!(!is_flow("https://a.example.com/webhook-test/x"));
        assert!(at("https://hook.eu1.make.com/x", "make.com", "/"));
        assert!(!at("https://notmake.com/x", "make.com", "/"));
    }

    #[test]
    fn every_place_in_an_address_has_its_part() {
        for a in &APPS {
            let mut left = a.address.to_string();
            for p in a.parts.iter().filter(|p| p.header.is_none()) {
                let slot = format!("{{{}}}", p.key);
                assert!(left.contains(&slot), "{} {}", a.id, p.key);
                left = left.replace(&slot, "");
            }
            assert!(!left.contains('{'), "{}", a.id);
        }
    }
}
