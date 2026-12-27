//! Where a chat's tokens go. Before a request its size is estimated part by part; the provider
//! then says what it really was, and the difference per model corrects every estimate after
//! it. What each request cost is added up in the usage ledger.

use super::providers::{Msg, ToolDef, Turn};
use super::{limits, toolbox, NAME};
use memora_state::assistant::{Store, Usage};
use memora_state::cadence;
use serde::Serialize;
use serde_json::{json, Map, Value};

/// The preference with how far off estimates are per model (`{key: ratio}`).
pub(crate) const RATIOS: &str = "token_ratios";
/// The preference with what a provider adds to every request by itself (`{key: tokens}`): a
/// router's own instructions, or how a chat is wrapped.
pub(crate) const ADDED: &str = "token_added";
/// A request this small shows what the provider adds: nearly nothing else is in it.
const SMALL: i64 = 1_000;
/// Below this an estimate says more about rounding than about the model.
const TOO_SMALL: i64 = 400;

/// Tokens in prose: about four letters to one in Latin script, fewer in others.
pub(crate) fn prose(text: &str) -> i64 {
    let ascii = text.bytes().filter(u8::is_ascii).count() as i64;
    let other = text.chars().filter(|c| !c.is_ascii()).count() as i64;
    (ascii + 3 * other + 3) / 4
}

/// Tokens in JSON: its brackets and quotes pack fewer characters to one than prose does,
/// about 3.7 as providers count what tools answer.
fn data(text: &str) -> i64 {
    (text.chars().count() as i64 * 3 + 10) / 11
}

/// A picture costs roughly this much on the common providers.
const PICTURE: i64 = 1_100;

/// A request's tokens by what they are for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub(crate) struct Parts {
    /// What the provider puts in front of every request.
    pub provider: i64,
    pub instructions: i64,
    pub tools: i64,
    /// What the owner wrote and attached.
    pub messages: i64,
    /// What Memora adds to their messages: the notes about them, the time, the mode, the summary
    /// of older messages.
    pub added: i64,
    pub pictures: i64,
    pub answers: i64,
    pub results: i64,
}

impl Parts {
    pub fn fixed(system: &str, tools: &[ToolDef]) -> Self {
        Self {
            instructions: prose(system),
            tools: tools.iter().map(toolbox::weight).sum(),
            ..Default::default()
        }
    }

    pub fn total(&self) -> i64 {
        self.provider
            + self.instructions
            + self.tools
            + self.messages
            + self.added
            + self.pictures
            + self.answers
            + self.results
    }

    pub fn with(mut self, history: &[Msg]) -> Self {
        for m in history {
            match m {
                Msg::User(text) => self.messages += prose(text),
                Msg::UserImages { text, images } => {
                    self.messages += prose(text);
                    self.pictures += PICTURE * images.len() as i64;
                }
                Msg::Assistant { text, calls, .. } => {
                    self.answers += prose(text)
                        + calls
                            .iter()
                            .map(|c| data(&c.arguments.to_string()) + 10)
                            .sum::<i64>();
                }
                Msg::Tool { output, .. } => self.results += data(output),
            }
        }
        self
    }

    /// Of the owner's messages only `own` is theirs; Memora added the rest.
    pub fn owning(mut self, own: i64) -> Self {
        let own = own.min(self.messages);
        self.added += self.messages - own;
        self.messages = own;
        self
    }

    /// Corrected by what the model's provider counts, with what it adds itself.
    pub fn at(self, ratio: f64, provider: i64) -> Self {
        let f = |n: i64| real(n, ratio);
        Self {
            provider,
            instructions: f(self.instructions),
            tools: f(self.tools),
            messages: f(self.messages),
            added: f(self.added),
            pictures: f(self.pictures),
            answers: f(self.answers),
            results: f(self.results),
        }
    }
}

pub(crate) fn of(history: &[Msg]) -> i64 {
    Parts::default().with(history).total()
}

pub(crate) fn real(estimate: i64, ratio: f64) -> i64 {
    (estimate as f64 * ratio).round() as i64
}

/// How the model's own count compares with the estimates (1 until it is known).
pub(crate) fn ratio(store: &Store, key: &str) -> f64 {
    store
        .prefs()
        .unwrap_or_default()
        .get(RATIOS)
        .and_then(|m| m[key].as_f64())
        .unwrap_or(1.0)
}

/// The tokens the provider of model `key` adds to every request. A model that has not shown it
/// yet goes by the others of the same provider.
pub(crate) fn added(store: &Store, key: &str) -> i64 {
    let prefs = store.prefs().unwrap_or_default();
    let Some(all) = prefs.get(ADDED).and_then(Value::as_object) else {
        return 0;
    };
    if let Some(n) = all.get(key).and_then(Value::as_i64) {
        return n;
    }
    let same = key.split_once('/').map_or(key, |k| k.0);
    let near: Vec<i64> = all
        .iter()
        .filter(|(k, _)| k.split_once('/').is_some_and(|k| k.0 == same))
        .filter_map(|(_, v)| v.as_i64())
        .collect();
    // They are close together when a router adds it; when they are not, it is not the provider.
    match (near.iter().min(), near.iter().max()) {
        (Some(lo), Some(hi)) if hi - lo <= 200 + lo / 5 => {
            near.iter().sum::<i64>() / near.len() as i64
        }
        _ => 0,
    }
}

/// Learn from a small request what the provider adds to it.
pub(crate) fn learn_added(store: &Store, key: &str, estimate: i64, turn: &Turn) {
    let Some(counted) = turn.input_tokens.filter(|n| *n > 0) else {
        return;
    };
    if estimate > SMALL {
        return;
    }
    // A handful is only how the messages are wrapped, or a rough estimate.
    let over = counted as i64 - estimate;
    let over = if over < 150 { 0 } else { over };
    let known = store
        .prefs()
        .unwrap_or_default()
        .get(ADDED)
        .and_then(|m| m[key].as_i64());
    if known.is_some_and(|k| (k - over).abs() < 40) {
        return;
    }
    put(store, ADDED, key, json!(over));
    // What the estimates were off by had this in it: of this model, and of those that go by it.
    let same = key.split_once('/').map_or(key, |k| k.0);
    let prefs = store.prefs().unwrap_or_default();
    let own = |k: &str| k != key && prefs.get(ADDED).is_some_and(|m| m[k].is_number());
    let mut ratios: Map<String, Value> = prefs
        .get(RATIOS)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    for (k, v) in ratios.iter_mut() {
        if k.split_once('/').is_some_and(|k| k.0 == same) && !own(k) {
            *v = json!(1.0);
        }
    }
    let _ = store.set_pref(RATIOS, &json!(ratios));
}

fn put(store: &Store, pref: &str, key: &str, v: Value) {
    let mut map: Map<String, Value> = store
        .prefs()
        .unwrap_or_default()
        .get(pref)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if map.len() >= 300 {
        map.clear();
    }
    map.insert(key.into(), v);
    let _ = store.set_pref(pref, &json!(map));
}

/// Learn from a request that was estimated at `estimate` tokens (without what the provider adds)
/// and counted by the provider.
pub(crate) fn learn(store: &Store, key: &str, estimate: i64, turn: &Turn) {
    let Some(counted) = turn.input_tokens.filter(|n| *n > 0) else {
        return;
    };
    if estimate < TOO_SMALL {
        return;
    }
    let sent = (counted as i64 - added(store, key)).max(1);
    let seen = (sent as f64 / estimate as f64).clamp(0.3, 4.0);
    if (seen / ratio(store, key) - 1.0).abs() < 0.01 {
        return;
    }
    put(store, RATIOS, key, json!((seen * 1000.0).round() / 1000.0));
}

/// A request that was cut off is paid for all the same, but no count comes back: add it as
/// estimated, for a provider that counts otherwise.
pub(crate) fn record_cut(store: &Store, chat: &str, key: &str, sent: i64, wrote: &str) {
    let counts = store
        .prefs()
        .unwrap_or_default()
        .get(RATIOS)
        .is_some_and(|m| m[key].is_number());
    if !counts {
        return;
    }
    let turn = Turn {
        input_tokens: u64::try_from(sent).ok(),
        output_tokens: u64::try_from(prose(wrote)).ok(),
        ..Default::default()
    };
    record(store, chat, key, "chat", &turn);
}

/// Add a request to the ledger. A provider that does not count leaves nothing to add.
pub(crate) fn record(store: &Store, chat: &str, key: &str, job: &str, turn: &Turn) {
    let n = |v: Option<u64>| i64::try_from(v.unwrap_or(0)).unwrap_or(i64::MAX);
    if turn.input_tokens.is_none() && turn.output_tokens.is_none() {
        return;
    }
    let _ = store.add_usage(
        chat,
        &Usage {
            day: cadence::day(0),
            model: key.into(),
            job: job.into(),
            requests: 1,
            input: n(turn.input_tokens),
            cached: n(turn.cached_tokens),
            told: turn.cached_tokens.is_some().into(),
            output: n(turn.output_tokens),
            thinking: n(turn.thinking_tokens),
        },
    );
}

/// The newest tool results stay whole when a reply outgrows its model.
const RESULTS_KEPT: usize = 4;

/// Bring a history that is still over `budget` under it by emptying old tool results, oldest
/// first. The model can run a tool again; a request that is too long gets no answer at all.
/// Whether anything was emptied.
pub(crate) fn empty_old_results(history: &mut [Msg], budget: i64) -> bool {
    let mut over = of(history) - budget;
    if over <= 0 {
        return false;
    }
    let note = format!("(Left out to make room. Run the tool again if {NAME} still needs this.)");
    let results = history
        .iter()
        .filter(|m| matches!(m, Msg::Tool { .. }))
        .count();
    let mut emptied = false;
    for m in history
        .iter_mut()
        .filter(|m| matches!(m, Msg::Tool { .. }))
        .take(results.saturating_sub(RESULTS_KEPT))
    {
        let Msg::Tool { output, .. } = m else {
            continue;
        };
        let saved = data(output) - data(&note);
        if saved <= 0 {
            continue;
        }
        output.clone_from(&note);
        emptied = true;
        over -= saved;
        if over <= 0 {
            break;
        }
    }
    if emptied {
        // Thinking is bound to the exact history it followed.
        for m in history.iter_mut() {
            if let Msg::Assistant { raw, .. } = m {
                *raw = None;
            }
        }
    }
    emptied
}

/// Most days one answer goes back.
pub(crate) const DAYS_MAX: i64 = 3660;

/// `GET /api/assistant/usage`: the ledger of the last `days` days, or of all of them, by day
/// and by model.
pub(crate) fn report(store: &Store, days: Option<i64>) -> Value {
    let from = cadence::day(days.unwrap_or(DAYS_MAX) - 1);
    let rows = store.usage_since(&from).unwrap_or_default();
    // Of all time: from the first day anything was sent.
    let first = match days {
        Some(_) => from,
        None => rows
            .first()
            .map_or_else(|| cadence::day(0), |u| u.day.clone()),
    };
    let sum = |rows: &[&Usage]| {
        let add = |f: fn(&Usage) -> i64| rows.iter().map(|u| f(u)).sum::<i64>();
        json!({
            "requests": add(|u| u.requests),
            "input": add(|u| u.input),
            "cached": add(|u| u.cached),
            "told": add(|u| u.told),
            "output": add(|u| u.output),
            "thinking": add(|u| u.thinking),
        })
    };
    let group = |name: &str, key: fn(&Usage) -> &str| {
        let mut names: Vec<&str> = rows.iter().map(key).collect();
        names.sort_unstable();
        names.dedup();
        let mut out: Vec<Value> = names
            .into_iter()
            .map(|n| {
                let mine: Vec<&Usage> = rows.iter().filter(|u| key(u) == n).collect();
                let mut v = sum(&mine);
                v[name] = json!(n);
                v
            })
            .collect();
        out.sort_by_key(|v| {
            std::cmp::Reverse(v["input"].as_i64().unwrap_or(0) + v["output"].as_i64().unwrap_or(0))
        });
        out
    };
    let mut dates: Vec<String> = (0..days.unwrap_or(DAYS_MAX))
        .map(cadence::day)
        .take_while(|d| *d >= first)
        .collect();
    dates.reverse();
    let by_day: Vec<Value> = dates
        .into_iter()
        .map(|d| {
            let mine: Vec<&Usage> = rows.iter().filter(|u| u.day == d).collect();
            let mut v = sum(&mine);
            v["day"] = json!(d);
            // Which models it went to, the largest first.
            let mut by: Vec<(&str, i64)> = Vec::new();
            for u in &mine {
                let n = u.input + u.output;
                match by.iter_mut().find(|m| m.0 == u.model) {
                    Some(m) => m.1 += n,
                    None => by.push((&u.model, n)),
                }
            }
            by.sort_by_key(|m| std::cmp::Reverse(m.1));
            v["models"] = by
                .into_iter()
                .map(|(m, n)| json!({"model": m, "tokens": n}))
                .collect();
            v
        })
        .collect();
    json!({
        "days": by_day,
        "models": group("model", |u| &u.model),
        "jobs": group("job", |u| &u.job),
        "total": sum(&rows.iter().collect::<Vec<_>>()),
    })
}

/// The window a chat may fill before its older part is folded: what the model holds, less
/// what is kept for the reply.
pub(crate) fn room(limits: &limits::Limits, reply: i64) -> i64 {
    (limits.context - reply).min(limits.input.unwrap_or(i64::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(input: u64) -> Turn {
        Turn {
            input_tokens: Some(input),
            cached_tokens: Some(input / 2),
            output_tokens: Some(10),
            ..Default::default()
        }
    }

    #[test]
    fn json_is_denser_than_prose_and_other_scripts_denser_than_latin() {
        assert_eq!(prose("abcdefgh"), 2);
        assert_eq!(data("{\"a\":1}"), 2);
        assert!(prose("日本語日本語") > prose("abcdef"));
    }

    #[test]
    fn estimates_follow_what_the_provider_counts() {
        let s = Store::open_memory().unwrap();
        assert_eq!(ratio(&s, "p/m"), 1.0);
        learn(&s, "p/m", 10_000, &turn(15_000));
        assert_eq!(ratio(&s, "p/m"), 1.5);
        assert_eq!(real(2_000, ratio(&s, "p/m")), 3_000);
        // A tiny request, or one nobody counted, teaches nothing.
        learn(&s, "p/m", 50, &turn(500));
        learn(&s, "p/m", 10_000, &Turn::default());
        assert_eq!(ratio(&s, "p/m"), 1.5);
        assert_eq!(ratio(&s, "p/other"), 1.0);
    }

    #[test]
    fn what_the_provider_adds_is_told_apart_from_what_is_sent() {
        let s = Store::open_memory().unwrap();
        // Naming a chat takes about 100 tokens; the router counts 2,100.
        learn_added(&s, "r/a", 100, &turn(2_100));
        assert_eq!(added(&s, "r/a"), 2_000);
        // Its other models get the same, another provider does not.
        assert_eq!(added(&s, "r/b"), 2_000);
        assert_eq!(added(&s, "p/m"), 0);
        // Old corrections had it in them.
        learn(&s, "r/a", 1_000, &turn(6_000));
        learn(&s, "r/c", 1_000, &turn(6_000));
        assert_eq!(ratio(&s, "r/c"), 4.0);
        learn_added(&s, "r/a", 100, &turn(2_200));
        assert_eq!((ratio(&s, "r/a"), ratio(&s, "r/c")), (1.0, 1.0));
        learn_added(&s, "r/a", 100, &turn(2_100));
        // A long request teaches nothing about it, and a few tokens are only the wrapping.
        learn_added(&s, "r/a", 5_000, &turn(9_000));
        learn_added(&s, "p/m", 100, &turn(130));
        assert_eq!((added(&s, "r/a"), added(&s, "p/m")), (2_000, 0));
        // The estimate itself was right all along.
        learn(&s, "r/a", 5_000, &turn(7_000));
        assert_eq!(ratio(&s, "r/a"), 1.0);
        let p = Parts {
            instructions: 1_000,
            messages: 500,
            ..Default::default()
        };
        let p = p.owning(20).at(ratio(&s, "r/a"), added(&s, "r/a"));
        assert_eq!((p.provider, p.messages, p.added), (2_000, 20, 480));
        assert_eq!(p.total(), 3_500);
    }

    #[test]
    fn a_reply_cut_off_still_counts() {
        let s = Store::open_memory().unwrap();
        record_cut(&s, "c", "p/m", 900, "some words");
        assert!(s.session_usage("c").unwrap().is_empty());
        learn(&s, "p/m", 10_000, &turn(12_000));
        record_cut(&s, "c", "p/m", 900, "some words");
        assert_eq!(s.session_usage("c").unwrap()[0].input, 900);
    }

    #[test]
    fn old_results_make_room_and_the_newest_stay() {
        let result = |i: usize| Msg::Tool {
            call_id: format!("c{i}"),
            name: "read_memory".into(),
            output: "x".repeat(3_000),
        };
        let mut h: Vec<Msg> = (0..6).map(result).collect();
        assert!(!empty_old_results(&mut h, 10_000));
        assert!(empty_old_results(&mut h, 4_500));
        let whole = h
            .iter()
            .filter(|m| matches!(m, Msg::Tool { output, .. } if output.len() == 3_000))
            .count();
        assert_eq!(whole, 5);
        assert!(empty_old_results(&mut h, 10));
        assert!(matches!(&h[5], Msg::Tool { output, .. } if output.len() == 3_000));
    }

    #[test]
    fn the_report_adds_up_by_day_model_and_job() {
        let s = Store::open_memory().unwrap();
        record(&s, "c", "p/m", "chat", &turn(100));
        record(&s, "c", "p/m", "sub", &turn(50));
        record(&s, "d", "p/n", "chat", &turn(10));
        record(&s, "d", "p/n", "chat", &Turn::default());
        let r = report(&s, Some(7));
        assert_eq!(r["days"].as_array().unwrap().len(), 7);
        assert_eq!(r["days"][6]["input"], 160);
        assert_eq!(r["total"]["requests"], 3);
        assert_eq!(r["models"][0]["model"], "p/m");
        assert_eq!(r["jobs"][0]["job"], "chat");
        assert_eq!(r["total"]["cached"], 80);
    }
}
