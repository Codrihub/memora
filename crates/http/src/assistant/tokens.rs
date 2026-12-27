//! Where a chat's tokens go. Before a request its size is estimated part by part; the provider
//! then says what it really was, and the difference per model corrects every estimate after
//! it. What each request cost is added up in the usage ledger.

use super::providers::{Msg, ToolDef, Turn};
use super::{civil_date, limits, toolbox, NAME};
use memora_state::assistant::{Store, Usage};
use serde::Serialize;
use serde_json::{json, Map, Value};

/// The preference with how far off estimates are per model (`{key: ratio}`).
pub(crate) const RATIOS: &str = "token_ratios";
/// Below this an estimate says more about rounding than about the model.
const TOO_SMALL: i64 = 400;

/// Tokens in prose: about four letters to one in Latin script, fewer in others.
pub(crate) fn prose(text: &str) -> i64 {
    let ascii = text.bytes().filter(u8::is_ascii).count() as i64;
    let other = text.chars().filter(|c| !c.is_ascii()).count() as i64;
    (ascii + 3 * other + 3) / 4
}

/// Tokens in JSON: its brackets and quotes pack only about three characters to one.
fn data(text: &str) -> i64 {
    (text.chars().count() as i64 + 2) / 3
}

/// A picture costs roughly this much on the common providers.
const PICTURE: i64 = 1_100;

/// A request's tokens by what they are for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub(crate) struct Parts {
    pub instructions: i64,
    pub tools: i64,
    /// What the owner wrote and attached, and the summary of older messages.
    pub messages: i64,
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
        self.instructions + self.tools + self.messages + self.pictures + self.answers + self.results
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

    /// Corrected by what the model's provider counts.
    pub fn at(self, ratio: f64) -> Self {
        let f = |n: i64| real(n, ratio);
        Self {
            instructions: f(self.instructions),
            tools: f(self.tools),
            messages: f(self.messages),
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

/// Learn from a request that was estimated at `estimate` tokens and counted by the provider.
pub(crate) fn learn(store: &Store, key: &str, estimate: i64, turn: &Turn) {
    let Some(counted) = turn.input_tokens.filter(|n| *n > 0) else {
        return;
    };
    if estimate < TOO_SMALL {
        return;
    }
    let seen = (counted as f64 / estimate as f64).clamp(0.3, 4.0);
    if (seen / ratio(store, key) - 1.0).abs() < 0.03 {
        return;
    }
    let mut map: Map<String, Value> = store
        .prefs()
        .unwrap_or_default()
        .get(RATIOS)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if map.len() >= 300 {
        map.clear();
    }
    map.insert(key.into(), json!((seen * 1000.0).round() / 1000.0));
    let _ = store.set_pref(RATIOS, &json!(map));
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
            day: civil_date(memora_state::now()),
            model: key.into(),
            job: job.into(),
            requests: 1,
            input: n(turn.input_tokens),
            cached: n(turn.cached_tokens),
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

/// `GET /api/assistant/usage`: the ledger of the last `days` days, by day and by model.
pub(crate) fn report(store: &Store, days: i64) -> Value {
    let today = memora_state::now();
    let day = |back: i64| civil_date(today - back * 86_400);
    let rows = store.usage_since(&day(days - 1)).unwrap_or_default();
    let sum = |rows: &[&Usage]| {
        let add = |f: fn(&Usage) -> i64| rows.iter().map(|u| f(u)).sum::<i64>();
        json!({
            "requests": add(|u| u.requests),
            "input": add(|u| u.input),
            "cached": add(|u| u.cached),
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
    let by_day: Vec<Value> = (0..days)
        .rev()
        .map(|back| {
            let d = day(back);
            let mine: Vec<&Usage> = rows.iter().filter(|u| u.day == d).collect();
            let mut v = sum(&mine);
            v["day"] = json!(d);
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
        assert_eq!(data("{\"a\":1}"), 3);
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
    fn old_results_make_room_and_the_newest_stay() {
        let result = |i: usize| Msg::Tool {
            call_id: format!("c{i}"),
            name: "read_memory".into(),
            output: "x".repeat(3_000),
        };
        let mut h: Vec<Msg> = (0..6).map(result).collect();
        assert!(!empty_old_results(&mut h, 10_000));
        assert!(empty_old_results(&mut h, 5_500));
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
        let r = report(&s, 7);
        assert_eq!(r["days"].as_array().unwrap().len(), 7);
        assert_eq!(r["days"][6]["input"], 160);
        assert_eq!(r["total"]["requests"], 3);
        assert_eq!(r["models"][0]["model"], "p/m");
        assert_eq!(r["jobs"][0]["job"], "chat");
        assert_eq!(r["total"]["cached"], 80);
    }
}
