//! `/access`: which addresses reach Memora at all. It works on the state database, not through the
//! web app, because an owner whose address is kept out needs it most.

use super::approvals::clean;
use super::jobs::{choose, line, sure};
use crate::{manage, ok, store, Ctx};
use anyhow::Result;
use console::style;
use dialoguer::theme::ColorfulTheme;
use dialoguer::Select;
use memora_state::access::{self, AccessAction, AccessRule, AccessStack, RuleKind};

/// Kind, its name, what to type, and an example.
const KINDS: [(RuleKind, &str, &str); 5] = [
    (RuleKind::Ip, "One address", "Address, such as 203.0.113.7"),
    (
        RuleKind::Cidr,
        "A whole network",
        "Network as address/size, such as 192.168.1.0/24",
    ),
    (
        RuleKind::Range,
        "A run of addresses",
        "First-last, such as 203.0.113.10-203.0.113.50",
    ),
    (
        RuleKind::Domain,
        "A web address: the name typed in the browser",
        "Name, such as memora.example.com or *.example.com",
    ),
    (RuleKind::All, "Everyone", ""),
];

/// `/access [test ADDRESS]`.
pub(super) fn run(ctx: &Ctx, theme: &ColorfulTheme, arg: Option<&str>) -> Result<()> {
    if let Some(a) = arg {
        return match a.split_once(char::is_whitespace).unwrap_or((a, "")) {
            ("test", what) => test(ctx, theme, what),
            _ => {
                println!(
                    "{} takes {} or nothing.",
                    style("/access").cyan(),
                    style("test ADDRESS").cyan()
                );
                Ok(())
            }
        };
    }
    let mut at = 0;
    loop {
        let now = store::read(ctx, access::load)?;
        println!("{}", style("Access rules").bold());
        println!(
            "  {}",
            style(
                "Checked from the top before the sign-in page; the first rule that fits decides."
            )
            .dim()
        );
        println!("  {}", style("This computer itself always gets in.").dim());
        let mut items: Vec<String> = now
            .rules
            .iter()
            .enumerate()
            .map(|(i, r)| format!("{:>2}  {}", i + 1, row(r)))
            .collect();
        items.push(format!(
            "    {}  everything else, when no rule fits",
            word(if now.default_allow {
                AccessAction::Allow
            } else {
                AccessAction::Block
            })
        ));
        items.push(format!("{} Add a rule", style("+").green().bold()));
        items.push("Test an address".into());
        items.push("Back".into());
        let n = now.rules.len();
        let Some(i) = Select::with_theme(theme)
            .with_prompt("Pick one to change it")
            .items(&items)
            .default(at.min(items.len() - 1))
            .max_length(15)
            .interact_opt()?
        else {
            return Ok(());
        };
        at = i;
        match i {
            _ if i < n => one(ctx, theme, &now, i)?,
            _ if i == n => {
                let mut new = now.clone();
                new.default_allow = !now.default_allow;
                println!(
                    "  {}",
                    if new.default_allow {
                        "Everything else would be let in. People still sign in and agents still need a key."
                    } else {
                        "Everything else would be kept out."
                    }
                );
                save(ctx, theme, &now, new, "Change it?", "default")?;
            }
            _ if i == n + 1 => add(ctx, theme, &now)?,
            _ if i == n + 2 => test(ctx, theme, "")?,
            _ => return Ok(()),
        }
        println!();
    }
}

fn word(a: AccessAction) -> console::StyledObject<&'static str> {
    match a {
        AccessAction::Allow => style("allow").green(),
        AccessAction::Block => style("block").red(),
    }
}

/// "block  203.0.113.7  one address".
fn row(r: &AccessRule) -> String {
    let what = match r.kind {
        RuleKind::Ip => "one address",
        RuleKind::Cidr => "whole network",
        RuleKind::Range => "run of addresses",
        RuleKind::Domain => "web address",
        RuleKind::All => "",
    };
    let mut rest: Vec<String> = vec![what.into(), clean(&r.note)];
    if !r.enabled {
        rest.push("off, skipped".into());
    }
    rest.retain(|x| !x.is_empty());
    format!(
        "{}  {}  {}",
        word(r.action),
        who(r),
        style(rest.join(" · ")).dim()
    )
}

fn who(r: &AccessRule) -> String {
    match r.kind {
        RuleKind::All => "everyone".into(),
        _ => clean(&r.value),
    }
}

fn one(ctx: &Ctx, theme: &ColorfulTheme, now: &AccessStack, i: usize) -> Result<()> {
    let r = &now.rules[i];
    let last = i + 1 == now.rules.len();
    let mut acts = vec![
        ("edit", "Change it"),
        ("toggle", if r.enabled { "Turn off" } else { "Turn on" }),
    ];
    if i > 0 {
        acts.push(("up", "Move up: checked earlier"));
    }
    if !last {
        acts.push(("down", "Move down: checked later"));
    }
    acts.push(("delete", "Delete"));
    acts.push(("back", "Back"));
    let labels: Vec<&str> = acts.iter().map(|a| a.1).collect();
    let Some(a) = choose(theme, &format!("Rule {}: {}", i + 1, who(r)), &labels)? else {
        return Ok(());
    };
    let mut new = now.clone();
    let mut ask = "";
    match acts[a].0 {
        "edit" => match ask_rule(theme, Some(r))? {
            Some(x) => new.rules[i] = x,
            None => return Ok(()),
        },
        "toggle" => new.rules[i].enabled = !r.enabled,
        "up" => new.rules.swap(i, i - 1),
        "down" => new.rules.swap(i, i + 1),
        "delete" => {
            new.rules.remove(i);
            ask = "Delete this rule?";
        }
        _ => return Ok(()),
    }
    save(ctx, theme, now, new, ask, acts[a].0)
}

fn add(ctx: &Ctx, theme: &ColorfulTheme, now: &AccessStack) -> Result<()> {
    let Some(r) = ask_rule(theme, None)? else {
        return Ok(());
    };
    let mut new = now.clone();
    let n = new.rules.len();
    let mut at = n;
    if n > 0 {
        match choose(
            theme,
            "Where in the list",
            &[
                "Last: checked after the others",
                "First: it wins over the others",
            ],
        )? {
            Some(1) => at = 0,
            Some(_) => {}
            None => return Ok(()),
        }
    }
    new.rules.insert(at, r);
    save(ctx, theme, now, new, "", "add")
}

/// Ask for a rule, starting from `old`; `None` when cancelled.
fn ask_rule(theme: &ColorfulTheme, old: Option<&AccessRule>) -> Result<Option<AccessRule>> {
    let pick = |prompt: &str, items: &[&str], at: usize| {
        Select::with_theme(theme)
            .with_prompt(prompt)
            .items(items)
            .default(at)
            .interact_opt()
    };
    let at = old.and_then(|r| KINDS.iter().position(|k| k.0 == r.kind));
    let Some(k) = pick("Who does it match", &KINDS.map(|k| k.1), at.unwrap_or(0))? else {
        return Ok(None);
    };
    let (kind, _, field) = KINDS[k];
    let mut value = old
        .filter(|r| r.kind == kind)
        .map(|r| r.value.clone())
        .unwrap_or_default();
    let mut rule = AccessRule {
        id: old.map_or_else(
            || {
                let t = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_millis());
                format!("r_{t}")
            },
            |r| r.id.clone(),
        ),
        kind,
        value: String::new(),
        action: AccessAction::Block,
        enabled: old.is_none_or(|r| r.enabled),
        note: old.map(|r| r.note.clone()).unwrap_or_default(),
    };
    loop {
        if kind == RuleKind::All {
            break;
        }
        value = line(theme, &format!("{field} (empty = back)"), &value, true)?;
        if value.is_empty() {
            return Ok(None);
        }
        rule.value = value.clone();
        match access::validate_rule(&rule) {
            Ok(()) => break,
            Err(e) => println!("  {} {}", style("!").yellow().bold(), clean(&e.to_string())),
        }
    }
    let allow = old.is_some_and(|r| r.action == AccessAction::Allow);
    let Some(a) = pick(
        "What happens",
        &[
            "Allow: let it in; people still sign in, agents still need a key",
            "Block: keep it out; it cannot even see the sign-in page",
        ],
        usize::from(!allow),
    )?
    else {
        return Ok(None);
    };
    if a == 0 {
        rule.action = AccessAction::Allow;
    }
    Ok(Some(rule))
}

/// The check the server does (`None`: the web address is not known).
fn lets_in(s: &AccessStack, ip: Option<&str>, domain: Option<&str>) -> bool {
    // The same rules in the gateway's own types: their JSON is the same.
    serde_json::to_value(s)
        .and_then(serde_json::from_value::<memora_gateway::AccessStack>)
        .is_ok_and(|g| g.evaluate(ip, domain) == memora_gateway::AccessAction::Allow)
}

/// Whether what no other rule names is kept out, and whether anything is let in before that.
fn closed(s: &AccessStack) -> (bool, bool) {
    let mut some = false;
    for r in s.rules.iter().filter(|r| r.enabled) {
        match (r.kind == RuleKind::All, r.action) {
            (true, AccessAction::Block) => return (true, some),
            (true, AccessAction::Allow) => return (false, true),
            (false, AccessAction::Allow) => some = true,
            _ => {}
        }
    }
    (!s.default_allow, some)
}

/// Addresses that used Memora lately, with who it was.
fn known(ctx: &Ctx) -> Result<Vec<(String, String)>> {
    let mut out: Vec<(String, String)> = store::sessions(ctx)?
        .into_iter()
        .map(|s| (s.ip, manage::device_name(&s.user_agent)))
        .chain(
            store::key_list(ctx)?
                .live
                .into_iter()
                .map(|k| (k.last_ip, k.name)),
        )
        .filter(|(ip, _)| ip.parse::<std::net::IpAddr>().is_ok())
        .collect();
    out.sort();
    out.dedup();
    Ok(out)
}

/// Say who would be kept out by `new` that gets in today.
fn warning(ctx: &Ctx, now: &AccessStack, new: &AccessStack) -> Result<Vec<String>> {
    let mut out = Vec::new();
    match (closed(now), closed(new)) {
        ((true, false), (true, false)) => {}
        (_, (true, false)) => out.push(
            "Nobody would get in any more: no browser and no agent, except from this computer."
                .to_string(),
        ),
        ((false, _), (true, true)) => out.push(
            "Everyone that no rule above lets in would be kept out. Is your own address allowed?"
                .to_string(),
        ),
        _ => {}
    }
    let snap = ctx.snapshot()?;
    let base = manage::public_base(ctx, &snap);
    let host = memora_gateway::url_host(&base);
    let host = host.as_deref().filter(|h| !h.contains('<'));
    let gone: Vec<String> = known(ctx)?
        .into_iter()
        .filter(|(ip, _)| lets_in(now, Some(ip), host) && !lets_in(new, Some(ip), host))
        .map(|(ip, name)| format!("{ip} ({})", clean(&name)))
        .collect();
    if !gone.is_empty() {
        out.push(format!(
            "These were here lately and would be kept out: {}.",
            gone.join(", ")
        ));
    }
    Ok(out)
}

/// Store `new` in place of `now`, after a warning or `ask`. `what` goes in the activity log.
fn save(
    ctx: &Ctx,
    theme: &ColorfulTheme,
    now: &AccessStack,
    new: AccessStack,
    ask: &str,
    what: &str,
) -> Result<()> {
    if new == *now {
        println!("No change.");
        return Ok(());
    }
    let warn = warning(ctx, now, &new)?;
    for w in &warn {
        for (i, l) in super::wrap(w, 72).iter().enumerate() {
            let mark = if i == 0 { "!" } else { " " };
            println!("  {} {l}", style(mark).yellow().bold());
        }
    }
    let ask = if warn.is_empty() {
        ask
    } else {
        "Do it anyway?"
    };
    if !ask.is_empty() && !sure(theme, ask)? {
        println!("Nothing changed.");
        return Ok(());
    }
    let was = now.clone();
    let detail = format!("{what}: {} rule(s)", new.rules.len());
    store::write(ctx, |tx| {
        if access::load(tx)? != was {
            return Err(memora_state::Error::Conflict(
                "the rules changed meanwhile; look at them again".into(),
            ));
        }
        access::save(tx, &new)?;
        store::log(tx, "access_rules", &detail)
    })?;
    ok(if ctx.server.is_some() {
        "Saved. It counts from the next request."
    } else {
        "Saved."
    });
    Ok(())
}

/// What an address (or a web address) would get, and which rule decides.
fn test(ctx: &Ctx, theme: &ColorfulTheme, what: &str) -> Result<()> {
    let mut what = what.trim().to_string();
    if what.is_empty() {
        what = line(
            theme,
            "Address to test, or a web address (empty = back)",
            "",
            true,
        )?;
        if what.is_empty() {
            return Ok(());
        }
    }
    let now = store::read(ctx, access::load)?;
    let ip = what.parse::<std::net::IpAddr>().ok();
    let (ip_s, domain) = match ip {
        Some(_) => (Some(what.as_str()), None),
        None => (None, Some(what.as_str())),
    };
    let allowed = lets_in(&now, ip_s, domain);
    let why = if ip.is_some_and(|i| i.to_canonical().is_loopback()) {
        "this computer always gets in".to_string()
    } else {
        deciding(&now, ip_s, domain)
            .map_or("no rule fits, so everything else decides".into(), |i| {
                format!("rule {} decides: {}", i + 1, who(&now.rules[i]))
            })
    };
    println!(
        "{} {} {}",
        clean(&what),
        if allowed {
            style("gets in").green().bold()
        } else {
            style("is kept out").red().bold()
        },
        style(format!("({why})")).dim()
    );
    Ok(())
}

/// The first rule that fits.
fn deciding(s: &AccessStack, ip: Option<&str>, domain: Option<&str>) -> Option<usize> {
    s.rules.iter().position(|r| {
        // Alone, against the opposite default, only a rule that fits gives its own answer.
        let allow = r.action == AccessAction::Allow;
        let alone = AccessStack {
            rules: vec![r.clone()],
            default_allow: !allow,
        };
        lets_in(&alone, ip, domain) == allow
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(kind: RuleKind, value: &str, action: AccessAction) -> AccessRule {
        AccessRule {
            id: value.into(),
            kind,
            value: value.into(),
            action,
            enabled: true,
            note: String::new(),
        }
    }

    #[test]
    fn knows_when_a_list_shuts_everyone_out() {
        use {AccessAction::*, RuleKind::*};
        let s = |rules: Vec<AccessRule>, default_allow| AccessStack {
            rules,
            default_allow,
        };
        let home = || rule(Cidr, "192.168.1.0/24", Allow);
        assert_eq!(closed(&s(vec![], true)), (false, false));
        assert_eq!(closed(&s(vec![], false)), (true, false));
        assert_eq!(closed(&s(vec![rule(All, "", Block)], true)), (true, false));
        assert_eq!(closed(&s(vec![home()], false)), (true, true));
        assert_eq!(
            closed(&s(vec![rule(All, "", Allow), rule(All, "", Block)], false)),
            (false, true)
        );
        let mut off = rule(All, "", Block);
        off.enabled = false;
        assert_eq!(closed(&s(vec![off], true)), (false, false));
    }

    #[test]
    fn names_the_rule_that_decides() {
        use {AccessAction::*, RuleKind::*};
        let mut s = AccessStack {
            rules: vec![
                rule(Ip, "203.0.113.7", Block),
                rule(Cidr, "203.0.113.0/24", Allow),
                rule(Domain, "*.example.com", Block),
            ],
            default_allow: false,
        };
        let at = |s: &AccessStack, ip| (deciding(s, Some(ip), None), lets_in(s, Some(ip), None));
        assert_eq!(at(&s, "203.0.113.7"), (Some(0), false));
        assert_eq!(at(&s, "203.0.113.8"), (Some(1), true));
        assert_eq!(at(&s, "198.51.100.1"), (None, false));
        assert_eq!(deciding(&s, None, Some("a.example.com")), Some(2));
        s.rules[0].enabled = false;
        assert_eq!(at(&s, "203.0.113.7"), (Some(1), true));
    }
}
