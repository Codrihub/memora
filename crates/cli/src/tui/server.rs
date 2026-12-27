//! The server's own settings, as in Settings in the browser: `/settings`, `/storage`,
//! `/backup list`, `/reset name`, and `/vault` on a running server.

use super::approvals::{clean, text};
use super::jobs::{choose, line, local, rows, sure, with_link};
use super::link::Link;
use super::welcome::LANGS;
use crate::{manage::ago, ok, Ctx};
use anyhow::{bail, Result};
use console::style;
use dialoguer::theme::ColorfulTheme;
use dialoguer::{Password, Select};
use serde_json::{json, Value};
use std::path::Path;

/// 1500000 bytes as "1.5 MB".
/// The same numbers as the web interface shows.
pub(super) fn size(n: u64) -> String {
    let f = n as f64;
    match n {
        0..=1023 => format!("{n} B"),
        1024..=10_239 => format!("{:.1} KB", f / 1024.0),
        10_240..=1_048_575 => format!("{:.0} KB", f / 1024.0),
        1_048_576..=104_857_599 => format!("{:.1} MB", f / 1_048_576.0),
        104_857_600..=1_073_741_823 => format!("{:.0} MB", f / 1_048_576.0),
        _ => format!("{:.1} GB", f / 1_073_741_824.0),
    }
}

/// Seconds as "3 hours", "30 days".
fn span(s: i64) -> String {
    let (n, unit) = match s {
        _ if s % 86_400 == 0 => (s / 86_400, "day"),
        _ if s % 3600 == 0 => (s / 3600, "hour"),
        _ => (s / 60, "minute"),
    };
    format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
}

/// `45m`, `3h` or `30d` in seconds.
fn seconds(s: &str) -> Option<i64> {
    let s = s.trim().to_lowercase();
    let (n, unit) = s.split_at(s.find(|c: char| !c.is_ascii_digit())?);
    let unit = match unit.trim() {
        "m" | "min" | "minute" | "minutes" => 60,
        "h" | "hour" | "hours" => 3600,
        "d" | "day" | "days" => 86_400,
        _ => return None,
    };
    n.parse::<i64>().ok()?.checked_mul(unit)
}

// ---------------- /settings ----------------

const LOGS: &str = "/api/logs/settings";
const MEDIA: &str = "/api/settings/media";

pub(super) fn settings(ctx: &Ctx, theme: &ColorfulTheme) -> Result<()> {
    with_link(ctx, "Settings", |link| {
        let mut at = 0;
        loop {
            let c = link.get("/api/config")?;
            let s = link.get("/api/settings")?;
            let l = link.get(LOGS)?;
            let m = link.get(MEDIA)?;
            let ttl = s["session_ttl"].as_i64().unwrap_or(0);
            let max = s["session_max_age"].as_i64().unwrap_or(0);
            let lang = text(&c, "language");
            let items = [
                format!("Server name                  {}", clean(text(&c, "realm"))),
                format!(
                    "Language of new devices      {}",
                    LANGS.iter().find(|x| x.0 == lang).map_or(lang, |x| x.1)
                ),
                format!("Sign out after inactivity    {}", span(ttl)),
                format!(
                    "Longest sign-in              {}",
                    if max == 0 {
                        "no limit".into()
                    } else {
                        span(max)
                    }
                ),
                format!(
                    "Activity log                 {} entries, {} of {} MB{}",
                    l["stats"]["lines"],
                    size(l["stats"]["bytes"].as_u64().unwrap_or(0)),
                    l["max_mb"],
                    match l["max_days"].as_i64().unwrap_or(0) {
                        0 => String::new(),
                        d => format!(", {d} days"),
                    }
                ),
                format!("Largest image                {} MB", m["max_image_mb"]),
                "Back".into(),
            ];
            println!(
                "  {}",
                style("These count at once. Port, address and the like are in /config.").dim()
            );
            let Some(i) = Select::with_theme(theme)
                .with_prompt("Settings")
                .items(&items)
                .default(at)
                .interact_opt()?
            else {
                return Ok(());
            };
            at = i;
            let done = match i {
                0 => {
                    let n = line(theme, "Server name (empty = back)", text(&c, "realm"), true)?;
                    save(link, "realm", (!n.is_empty()).then(|| json!(n)))
                }
                1 => {
                    let names: Vec<&str> = LANGS.iter().map(|x| x.1).collect();
                    let now = LANGS.iter().position(|x| x.0 == lang).unwrap_or(0);
                    let to = Select::with_theme(theme)
                        .with_prompt("Language")
                        .items(&names)
                        .default(now)
                        .max_length(15)
                        .interact_opt()?;
                    save(link, "language", to.map(|i| json!(LANGS[i].0)))
                }
                2 => ask_span(
                    theme,
                    "Sign out after how long, such as 45m, 3h or 30d",
                    ttl,
                )
                .and_then(|v| save(link, "session_ttl", v)),
                3 => ask_span(
                    theme,
                    "Longest sign-in, such as 12h or 90d; 0 = no limit",
                    max,
                )
                .and_then(|v| save(link, "session_max_age", v)),
                4 => log_limits(link, theme, &l),
                5 => {
                    let now = m["max_image_mb"].to_string();
                    let v = line(
                        theme,
                        "Largest image in MB, 0.1 to 50 (empty = back)",
                        &now,
                        true,
                    )?;
                    match v.replace(',', ".").parse::<f64>() {
                        _ if v.is_empty() => Ok(()),
                        Ok(n) => link
                            .post(MEDIA, json!({ "max_image_mb": n }))
                            .map(|_| ok("Saved.")),
                        Err(_) => Err(anyhow::anyhow!("a number of MB, such as 10")),
                    }
                }
                _ => return Ok(()),
            };
            // A value that does not fit is no reason to leave the page.
            if let Err(e) = done {
                let why = format!("{e:#}");
                let why = if why.contains("session_max_age") {
                    "the longest sign-in must be at least the time until sign-out, or 0"
                } else {
                    &why
                };
                println!("{} {}", style("Not saved:").yellow().bold(), clean(why));
            }
            println!();
        }
    })
}

fn save(link: &Link, key: &str, v: Option<Value>) -> Result<()> {
    if let Some(v) = v {
        link.post("/api/settings/server", json!({ key: v }))?;
        ok("Saved.");
    }
    Ok(())
}

fn ask_span(theme: &ColorfulTheme, ask: &str, now: i64) -> Result<Option<Value>> {
    let shown = match now {
        0 => "0".to_string(),
        n if n % 86_400 == 0 => format!("{}d", n / 86_400),
        n if n % 3600 == 0 => format!("{}h", n / 3600),
        n => format!("{}m", n / 60),
    };
    let v = line(theme, &format!("{ask} (empty = back)"), &shown, true)?;
    match v.as_str() {
        "" => Ok(None),
        "0" => Ok(Some(json!(0))),
        v => match seconds(v) {
            Some(s) => Ok(Some(json!(s))),
            None => bail!("a time such as 45m, 3h or 30d"),
        },
    }
}

/// Whether these limits delete entries the moment they are saved.
fn trims(stats: &Value, mb: i64, days: i64, now: i64) -> bool {
    stats["lines"].as_u64().unwrap_or(0) > 0
        && (stats["bytes"].as_i64().unwrap_or(0) > mb * 1_048_576
            || (days > 0
                && stats["oldest"]
                    .as_f64()
                    .is_some_and(|t| (t as i64) < now - days * 86_400)))
}

fn log_limits(link: &Link, theme: &ColorfulTheme, l: &Value) -> Result<()> {
    let ask = |what: &str, now: &Value| line(theme, what, &now.to_string(), true);
    let mb = ask("Size in MB, 1 to 512 (empty = back)", &l["max_mb"])?;
    if mb.is_empty() {
        return Ok(());
    }
    let days = ask(
        "Days to keep, 0 = no age limit (empty = back)",
        &l["max_days"],
    )?;
    if days.is_empty() {
        return Ok(());
    }
    let (Ok(mb), Ok(days)) = (mb.parse::<i64>(), days.parse::<i64>()) else {
        bail!("whole numbers, such as 8 MB and 90 days");
    };
    if !(1..=512).contains(&mb) || !(0..=3650).contains(&days) {
        bail!("1 to 512 MB and 0 to 3650 days");
    }
    if trims(&l["stats"], mb, days, memora_state::now()) {
        println!(
            "  The log holds {} entries. The oldest ones are deleted at once to fit, for good.",
            l["stats"]["lines"]
        );
        if !sure(theme, "Save and delete them?")? {
            println!("Nothing changed.");
            return Ok(());
        }
    }
    link.post(LOGS, json!({ "max_mb": mb, "max_days": days }))?;
    ok("Saved.");
    Ok(())
}

// ---------------- /storage ----------------

pub(super) fn storage(ctx: &Ctx, theme: &ColorfulTheme) -> Result<()> {
    const HEALTH: &str = "/api/storage/health";
    with_link(ctx, "Storage", |link| {
        let mut v = link.get(&format!("{HEALTH}?fresh=1"))?;
        loop {
            println!("{}", style("Storage").bold());
            if let Some(free) = v["disk"]["free_bytes"].as_u64() {
                let total = v["disk"]["total_bytes"].as_u64().unwrap_or(0);
                println!(
                    "  {}",
                    style(format!(
                        "{} of {} free on the disk",
                        size(free),
                        size(total)
                    ))
                    .dim()
                );
            }
            let kinds = rows(&v["kinds"]);
            let mut items: Vec<String> = kinds
                .iter()
                .map(|k| {
                    let used = format!(
                        "{:<7} {:>9}  {} {}",
                        text(k, "kind"),
                        size(k["used_bytes"].as_u64().unwrap_or(0)),
                        k["count"],
                        text(k, "kind")
                    );
                    let limit = k["limit_mb"].as_f64().map_or("no limit".into(), |mb| {
                        format!("{}% of {mb} MB", k["percent"])
                    });
                    let level = match text(k, "level") {
                        "ok" => style(limit).dim(),
                        _ => style(limit).yellow(),
                    };
                    format!("{used}  {level}")
                })
                .collect();
            for w in rows(&v["warnings"]) {
                println!(
                    "  {} {}",
                    style("!").yellow().bold(),
                    clean(text(&w, "message"))
                );
            }
            items.push("Back".into());
            let Some(k) =
                choose(theme, "Pick one to set its limit", &items)?.and_then(|i| kinds.get(i))
            else {
                return Ok(());
            };
            let kind = text(k, "kind");
            let now = k["limit_mb"]
                .as_f64()
                .map_or(String::new(), |n| n.to_string());
            println!(
                "  A limit only warns, here, in the browser and to agents. Nothing is deleted."
            );
            let to = line(
                theme,
                &format!("Limit for {kind} in MB (0 = none, empty = back)"),
                &now,
                true,
            )?;
            if to.is_empty() {
                continue;
            }
            let Ok(mb) = to.replace(',', ".").parse::<f64>() else {
                println!("A number of MB, such as 500.");
                continue;
            };
            v = link.post(HEALTH, json!({ format!("{kind}_mb"): mb }))?;
            ok("Saved.");
            println!();
        }
    })
}

// ---------------- /backup list ----------------

pub(super) fn backups(ctx: &Ctx, theme: &ColorfulTheme) -> Result<()> {
    loop {
        let state = ctx.state.clone();
        let v = crate::db::as_owner(&ctx.state, move || {
            Ok(json!(memora_state::backup::list(&state)))
        })?;
        let list = rows(&v);
        if list.is_empty() {
            println!("No backups yet. /backup makes one; /backup auto makes them by itself.");
            return Ok(());
        }
        let mut items: Vec<String> = list
            .iter()
            .map(|b| {
                let mut with = vec![size(
                    b["size"].as_u64().unwrap_or(0) + b["mnemo_size"].as_u64().unwrap_or(0),
                )];
                if b["mnemo"] == true {
                    with.push("with Mnemo".into());
                }
                if let Some(t) = b["until"].as_i64().filter(|_| b["pinned"] != true) {
                    with.push(format!("goes {}", local(t)));
                }
                if text(b, "kind") == "pre-restore" {
                    with.push("from before a restore".into());
                }
                format!(
                    "{:<11} {}  {}",
                    ago(b["modified"].as_i64().unwrap_or(0)),
                    clean(text(b, "name")),
                    style(with.join(" · ")).dim()
                )
            })
            .collect();
        items.push(format!("Delete all {}", list.len()));
        items.push("Back".into());
        let i = choose(theme, "Backups, newest first", &items)?;
        if i == Some(list.len()) {
            if sure(theme, "Delete every backup? They cannot come back.")? {
                crate::db::delete_backups(ctx, None)?;
            }
            continue;
        }
        let Some(b) = i.and_then(|i| list.get(i)) else {
            return Ok(());
        };
        let name = text(b, "name");
        let dir = std::path::absolute(ctx.state.join("backups"))?;
        let file = dir.join(name);
        println!("\n  {}", file.display());
        println!(
            "  {}",
            style("Copy it to another computer, from there:").dim()
        );
        let stem = name.trim_end_matches(".db").trim_end_matches(".zip");
        println!("    scp 'USER@SERVER:{}/{stem}*' .", dir.display());
        println!("  {}\n", style("Put it back with /restore.").dim());
        if choose(theme, "Action", &["Back", "Delete"])? == Some(1) {
            crate::db::delete_backups(ctx, Some(name))?;
        }
    }
}

// ---------------- /reset name, /vault ----------------

/// A new username; every device stays signed in.
pub(super) fn username(ctx: &Ctx, theme: &ColorfulTheme) -> Result<()> {
    with_link(ctx, "Username", |link| {
        let now = ctx.owner()?.unwrap_or_default();
        println!("  Devices stay signed in. The new name is for the next sign-in.");
        let name = line(theme, "New username (empty = back)", &now, true)?.to_lowercase();
        if name.is_empty() || name == now {
            println!("Nothing changed.");
            return Ok(());
        }
        if !memora_gateway::valid_username(&name) {
            bail!("a username has 1 to 32 letters, digits, - _ or .");
        }
        let pw = Password::with_theme(theme)
            .with_prompt("Your Memora password (empty = back)")
            .allow_empty_password(true)
            .interact()?;
        if pw.is_empty() {
            println!("Nothing changed.");
            return Ok(());
        }
        link.post(
            "/api/settings/username",
            json!({ "username": name, "current": pw }),
        )?;
        ok(&format!("You sign in as {name} from now on."));
        Ok(())
    })
}

/// Switch the running server to the vault folder `dir`. `false` when it was not done.
pub(super) fn switch_vault(ctx: &Ctx, theme: &ColorfulTheme, dir: &Path) -> Result<bool> {
    println!("  The running server switches at once: you and your agents see the notes of the new");
    println!("  folder. Nothing is moved or copied, and switching back brings the old notes back.");
    if !sure(theme, &format!("Switch to {}?", dir.display()))? {
        println!("Vault unchanged.");
        return Ok(false);
    }
    with_link(ctx, "Vault", |link| {
        let r = link.post(
            "/api/settings/vault",
            json!({ "path": dir.to_string_lossy() }),
        )?;
        let n = r["stats"]["notes"].as_u64().unwrap_or(0);
        ok(&format!(
            "Vault is {} now ({n} note{}).",
            clean(text(&r, "vault")),
            if n == 1 { "" } else { "s" }
        ));
        Ok(())
    })?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_and_sizes_read_plainly() {
        assert_eq!(
            [span(10_800), span(86_400), span(2_700)],
            ["3 hours", "1 day", "45 minutes"]
        );
        assert_eq!(seconds("3h"), Some(10_800));
        assert_eq!(seconds("30 days"), Some(2_592_000));
        for bad in ["", "3", "h", "3w", "-3h"] {
            assert_eq!(seconds(bad), None, "{bad}");
        }
        assert_eq!(
            [size(1_500), size(1_500_000), size(2_000_000_000)],
            ["1.5 KB", "1.4 MB", "1.9 GB"]
        );
    }

    #[test]
    fn knows_when_a_lower_limit_deletes() {
        let s = json!({"lines": 10, "bytes": 3_000_000, "oldest": 1000.0});
        let day = 86_400;
        assert!(trims(&s, 2, 0, 1000), "too big");
        assert!(!trims(&s, 4, 0, 1000));
        assert!(trims(&s, 4, 1, 1000 + 2 * day), "too old");
        assert!(!trims(&json!({"lines": 0, "bytes": 9e9}), 1, 1, 0), "empty");
    }
}
