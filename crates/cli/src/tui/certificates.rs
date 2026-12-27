//! `/certificates`: servers of the owner's own that Memora trusts, as in Settings, Certificates.

use super::approvals::{clean, text};
use super::jobs::sure;
use super::jobs::with_link;
use super::jobs::{choose, line, rows};
use super::link::Link;
use super::{ok, Ctx};
use anyhow::{Context, Result};
use console::style;
use dialoguer::theme::ColorfulTheme;
use serde_json::{json, Value};

const PATH: &str = "/api/certificates";

pub(super) fn certificates(ctx: &Ctx, theme: &ColorfulTheme) -> Result<()> {
    with_link(ctx, "Certificates", |link| loop {
        let v = link.get(PATH)?;
        let list = rows(&v["certificates"]);
        if list.is_empty() {
            println!(
                "None yet, and most people need none: public authorities are trusted by themselves.\n\
                 Add one for a server whose certificate you made yourself."
            );
        }
        let mut items: Vec<String> = list
            .iter()
            .map(|c| {
                let until = rows(&c["certificates"])
                    .first()
                    .map(|x| clean(text(x, "until")))
                    .unwrap_or_default();
                let name = clean(text(c, "name"));
                format!(
                    "{name}  {}",
                    style(format!("{} · until {until}", counts(c))).dim()
                )
            })
            .collect();
        items.push(format!("{} Add certificate", style("+").green().bold()));
        items.push("Back".into());
        match choose(theme, "Certificates", &items)? {
            Some(i) if i < list.len() => one(link, theme, &list[i], text(&v, "phrase"))?,
            Some(i) if i == list.len() => {
                add(link, theme, None)?;
            }
            _ => return Ok(()),
        }
    })
}

fn counts(c: &Value) -> String {
    if c["everywhere"] == true {
        return "everything Memora connects to".into();
    }
    let hosts = rows(&c["hosts"]);
    let hosts: Vec<String> = hosts.iter().filter_map(Value::as_str).map(clean).collect();
    hosts.join(", ")
}

fn show(c: &Value) {
    for x in rows(&c["certificates"]) {
        let of = |k: &str| clean(text(&x, k));
        println!("  {}", style(of("name")).bold());
        println!(
            "  issued by {} · {} to {}",
            of("issuer"),
            of("from"),
            of("until")
        );
        println!("  SHA-256 {}", of("fingerprint"));
    }
}

fn one(link: &Link, theme: &ColorfulTheme, c: &Value, phrase: &str) -> Result<()> {
    println!("\n{}", style(clean(text(c, "name"))).bold());
    show(c);
    println!("  counts for {}", counts(c));
    let used = rows(&c["used_by"]);
    if !used.is_empty() {
        let names: Vec<String> = used.iter().map(|u| clean(text(u, "name"))).collect();
        println!("  used by {}", names.join(", "));
    }
    println!();
    let mut b = json!({ "id": text(c, "id") });
    match choose(
        theme,
        "Action",
        &[
            "Change the name",
            "Change where it counts",
            "Stop trusting it",
            "Back",
        ],
    )? {
        Some(0) => b["name"] = json!(line(theme, "Name", text(c, "name"), false)?),
        Some(1) => {
            let Some((hosts, everywhere)) = ask_where(theme, c)? else {
                return Ok(());
            };
            if everywhere && c["everywhere"] != true && !typed(theme, phrase)? {
                return Ok(());
            }
            b["hosts"] = json!(hosts);
            b["everywhere"] = json!(everywhere);
            b["confirm"] = json!(phrase);
        }
        Some(2) => {
            if sure(
                theme,
                "Stop trusting it? What uses it can no longer connect.",
            )? {
                let id = text(c, "id");
                link.post(&format!("{PATH}/{id}"), json!({ "action": "delete" }))?;
                ok("No longer trusted.");
            }
            return Ok(());
        }
        _ => return Ok(()),
    }
    link.post(PATH, b)?;
    ok("Saved.");
    Ok(())
}

/// The servers it counts for, and whether for all there is; `None` to go back.
fn ask_where(theme: &ColorfulTheme, c: &Value) -> Result<Option<(Vec<String>, bool)>> {
    let hosts: Vec<String> = rows(&c["hosts"])
        .iter()
        .filter_map(|h| h.as_str().map(str::to_string))
        .collect();
    let ways = [
        "For certain servers",
        "For everything Memora connects to (only an authority you run yourself)",
        "Back",
    ];
    match choose(theme, "Where it counts", &ways)? {
        Some(0) => {
            let s = line(
                theme,
                "Names of the servers, with commas between them",
                &hosts.join(", "),
                true,
            )?;
            let s = s.split([',', ' ']).map(str::trim).filter(|x| !x.is_empty());
            Ok(Some((s.map(str::to_string).collect(), false)))
        }
        Some(1) => Ok(Some((hosts, true))),
        _ => Ok(None),
    }
}

fn typed(theme: &ColorfulTheme, phrase: &str) -> Result<bool> {
    println!(
        "\n{} Whoever holds the key of this certificate can pose as such a server: read what you\n  \
         send, take the key and change the answers. Trust it only if it is your own, and\n  \
         compare the fingerprint with the one on your server. You do this at your own risk.\n",
        style("!").yellow().bold()
    );
    let said = line(
        theme,
        &format!("Type \"{phrase}\" to go on (empty = back)"),
        "",
        true,
    )?;
    if said != phrase {
        println!("Nothing changed.");
    }
    Ok(said == phrase)
}

/// Trust one more. `at` is where the server is, when that is known: `url`, or the `webhook` that
/// has it.
fn add(link: &Link, theme: &ColorfulTheme, at: Option<Value>) -> Result<()> {
    let look = format!("{PATH}/look");
    let ways = [
        "Get it from the server",
        "Use a file on this computer",
        "Back",
    ];
    let (ca, read) = match choose(theme, "Where from", &ways)? {
        Some(0) => {
            let at = match at {
                Some(at) => at,
                None => {
                    let u = line(theme, "Address of the server (empty = back)", "", true)?;
                    if u.is_empty() {
                        return Ok(());
                    }
                    json!({ "url": u })
                }
            };
            let r = link.post(&look, at)?;
            if r["public"] == true {
                println!(
                    "A public authority vouches for this server already. There is nothing to add."
                );
                return Ok(());
            }
            (text(&r, "ca").to_string(), r)
        }
        Some(1) => {
            let path = line(
                theme,
                "Certificate file (.crt or .pem; empty = back)",
                "",
                true,
            )?;
            if path.is_empty() {
                return Ok(());
            }
            let ca = std::fs::read_to_string(&path).with_context(|| format!("reading {path}"))?;
            let r = link.post(&look, json!({ "ca": ca }))?;
            (ca, r)
        }
        _ => return Ok(()),
    };
    println!();
    show(&read);
    match read["own"].as_bool() {
        Some(true) => println!(
            "  The certificate of the server itself. Exactly this one is trusted, so when the\n  \
             server gets a new one, trust that again."
        ),
        Some(false) => println!(
            "  The authority that signed the certificate of the server. New ones it signs are\n  \
             trusted too."
        ),
        None => {}
    }
    println!("  To compare, on your server:");
    println!("  openssl x509 -noout -fingerprint -sha256 -in cert.pem\n");
    let host = text(&read, "host");
    let first = rows(&read["certificates"]);
    let name = if host.is_empty() {
        first.first().map(|c| text(c, "name")).unwrap_or("")
    } else {
        host
    };
    let name = line(theme, "Name", &clean(name), false)?;
    let known: Vec<&str> = Some(host).filter(|h| !h.is_empty()).into_iter().collect();
    let Some((hosts, everywhere)) = ask_where(theme, &json!({ "hosts": known }))? else {
        return Ok(());
    };
    let phrase = text(&read, "phrase");
    if !typed(theme, phrase)? {
        return Ok(());
    }
    link.post(
        PATH,
        json!({"name": name, "ca": ca, "hosts": hosts, "everywhere": everywhere, "confirm": phrase}),
    )?;
    ok("Trusted.");
    Ok(())
}

/// From a provider or a webhook: what its server is trusted by, else the way to trust it.
pub(super) fn for_server(link: &Link, theme: &ColorfulTheme, host: &str, at: Value) -> Result<()> {
    let v = link.get(PATH)?;
    let list = rows(&v["certificates"]);
    let mine = list
        .iter()
        .find(|c| rows(&c["hosts"]).iter().any(|h| h == host));
    match mine.or_else(|| list.iter().find(|c| c["everywhere"] == true)) {
        Some(c) => one(link, theme, c, text(&v, "phrase")),
        None => add(link, theme, Some(at)),
    }
}
