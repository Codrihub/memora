//! What each model can hold and do. Providers report it unevenly (OpenAI's list gives only
//! names), so every figure comes from the best source there is: what the owner set for this
//! model at this provider, the provider's own answer, the same model at another provider, what
//! its maker documents, and only then a guess.
//!
//! A model is known by its provider and its id together: the same id behind a router can have
//! a smaller window or no pictures. The settings of a model that leaves a provider's list stay,
//! and count again when it comes back.

use super::{providers, DEFAULT_CONTEXT, DEFAULT_MAX_OUTPUT};
use memora_state::assistant::{Abilities, Model, Store};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

/// The preference with the owner's settings per model key (`{key: Own}`).
pub(crate) const OWN: &str = "model_settings";
/// The preference with the limits a provider's refusals taught (`{key: tokens}`).
pub(crate) const LEARNED: &str = "model_learned";

const CONTEXT_RANGE: std::ops::RangeInclusive<i64> = 2_000..=20_000_000;
/// Kept free for a reply (and the thinking before it) where only the documentation speaks.
const ROOMY_REPLY: i64 = 16_384;
const OUTPUT_RANGE: std::ops::RangeInclusive<i64> = 64..=1_000_000;

/// What the owner set for one model; the rest follows the provider.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Own {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vision: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub images: Option<bool>,
}

impl Own {
    fn can(&self) -> Abilities {
        Abilities {
            vision: self.vision,
            tools: self.tools,
            thinking: self.thinking,
            images: self.images,
        }
    }
}

/// Where a figure comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum From {
    You,
    /// The provider refused a longer request and named its limit.
    Refused,
    Provider,
    /// The same model at another provider.
    Twin,
    /// Its maker's documentation.
    Known,
    /// The owner's default for models nobody describes.
    Default,
    Guess,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub(crate) struct Limits {
    pub context: i64,
    pub context_from: From,
    /// The longest request, where it is shorter than the window.
    #[serde(skip)]
    pub input: Option<i64>,
    pub output: i64,
    pub output_from: From,
    pub can: Abilities,
}

impl Limits {
    /// Whether the window is this model's own, not a stand-in.
    pub fn context_known(&self) -> bool {
        !matches!(self.context_from, From::Default | From::Guess)
    }
}

/// A model its maker documents, by the start of its id.
struct Known {
    id: &'static str,
    context: i64,
    input: Option<i64>,
    output: Option<i64>,
    vision: bool,
    tools: bool,
    images: bool,
}

const fn known(id: &'static str, context: i64, output: i64) -> Known {
    Known {
        id,
        context,
        input: None,
        output: if output > 0 { Some(output) } else { None },
        vision: true,
        tools: true,
        images: false,
    }
}

const fn asks_up_to(mut k: Known, input: i64) -> Known {
    k.input = Some(input);
    k
}

const fn blind(mut k: Known) -> Known {
    k.vision = false;
    k
}

const fn painter(mut k: Known) -> Known {
    (k.tools, k.images) = (false, true);
    k
}

/// From the makers' own model pages, read on 2026-12-25. The longest matching start wins.
const KNOWN: &[Known] = &[
    // developers.openai.com/api/docs/models
    asks_up_to(known("gpt-6", 1_050_000, 128_000), 922_000),
    asks_up_to(known("gpt-5.6", 1_050_000, 128_000), 922_000),
    asks_up_to(known("gpt-5.5", 1_050_000, 128_000), 922_000),
    asks_up_to(known("gpt-5.4", 1_050_000, 128_000), 922_000),
    asks_up_to(known("gpt-5.4-mini", 400_000, 128_000), 272_000),
    asks_up_to(known("gpt-5.4-nano", 400_000, 128_000), 272_000),
    asks_up_to(known("gpt-5", 400_000, 128_000), 272_000),
    known("gpt-4.1", 1_047_576, 32_768),
    known("gpt-4o", 128_000, 16_384),
    known("o3", 200_000, 100_000),
    blind(known("o3-mini", 200_000, 100_000)),
    known("o4-mini", 200_000, 100_000),
    // ai.google.dev, one page per model
    known("gemini-4", 1_048_576, 65_536),
    known("gemini-3", 1_048_576, 65_536),
    known("gemini-2.5", 1_048_576, 65_536),
    painter(known("gemini-nano-banana", 131_072, 65_536)),
    painter(known("gemini-3.1-flash-image", 131_072, 32_768)),
    painter(known("gemini-3-pro-image", 65_536, 32_768)),
    // api-docs.deepseek.com
    known("deepseek-flash", 1_000_000, 384_000),
    blind(known("deepseek-v4-pro", 1_000_000, 384_000)),
    // docs.x.ai
    known("grok-4.7", 500_000, 0),
    known("grok-4.6", 500_000, 0),
    known("grok-4.5", 500_000, 0),
    known("grok-4.3", 1_000_000, 0),
    // docs.mistral.ai
    known("mistral-5", 1_000_000, 256_000),
    known("mistral-large", 1_000_000, 0),
    known("mistral-small", 256_000, 0),
    known("ministral", 256_000, 0),
    // alibabacloud.com/help/en/model-studio
    known("qwen4", 1_000_000, 131_072),
    known("qwen3.8", 1_000_000, 131_072),
    known("qwen3.7", 1_000_000, 131_072),
];

/// A model id without a router's prefix and variant (`openai/gpt-6-luna:free` is `gpt-6-luna`).
fn bare(model: &str) -> String {
    let m = model.rsplit('/').next().unwrap_or(model);
    m.split(':').next().unwrap_or(m).to_ascii_lowercase()
}

fn documented(bare: &str) -> Option<&'static Known> {
    KNOWN
        .iter()
        .filter(|k| {
            bare.strip_prefix(k.id)
                .is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_alphanumeric()))
        })
        .max_by_key(|k| k.id.len())
}

/// Every model's limits, read once from the store.
pub(crate) struct Table {
    models: Vec<Model>,
    own: Map<String, Value>,
    learned: Map<String, Value>,
    default_context: Option<i64>,
    default_output: Option<i64>,
    /// Providers that are OpenAI itself: its chat models draw through its own image tool.
    openai: Vec<String>,
}

impl Table {
    pub fn load(store: &Store) -> Self {
        let prefs = store.prefs().unwrap_or_default();
        let map = |k: &str| {
            prefs
                .get(k)
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default()
        };
        Self {
            models: store.models().unwrap_or_default(),
            own: map(OWN),
            learned: map(LEARNED),
            default_context: prefs.get("context_tokens").and_then(Value::as_i64),
            default_output: prefs.get("max_output_tokens").and_then(Value::as_i64),
            openai: store
                .providers()
                .unwrap_or_default()
                .into_iter()
                .filter(|p| p.kind == "openai")
                .map(|p| p.id)
                .collect(),
        }
    }

    pub fn own(&self, key: &str) -> Own {
        self.own
            .get(key)
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default()
    }

    pub fn of(&self, provider: &str, model: &str) -> Limits {
        let key = format!("{provider}/{model}");
        let own = self.own(&key);
        let row = self
            .models
            .iter()
            .find(|m| m.provider_id == provider && m.model_id == model);
        let id = bare(model);
        let twins: Vec<&Model> = self
            .models
            .iter()
            .filter(|m| m.provider_id != provider && bare(&m.model_id) == id)
            .collect();
        // The smallest: a request that fits there fits anywhere.
        let twin = |f: fn(&Model) -> Option<i64>| twins.iter().filter_map(|m| f(m)).min();
        let doc = documented(&id);

        let (context, context_from) = first(&[
            (own.context, From::You),
            (row.and_then(|m| m.context_window), From::Provider),
            (twin(|m| m.context_window), From::Twin),
            (doc.map(|k| k.context), From::Known),
            (self.default_context, From::Default),
        ])
        .unwrap_or((DEFAULT_CONTEXT, From::Guess));
        let (context, context_from) = match self.learned.get(&key).and_then(Value::as_i64) {
            Some(n) if n < context || context_from == From::Guess => (n, From::Refused),
            _ => (context, context_from),
        };
        let (output, output_from) = first(&[
            (own.output, From::You),
            (row.and_then(|m| m.max_output), From::Provider),
            (twin(|m| m.max_output), From::Twin),
            (self.default_output, From::Default),
            (
                doc.and_then(|k| k.output).map(|n| n.min(ROOMY_REPLY)),
                From::Known,
            ),
        ])
        .unwrap_or((DEFAULT_MAX_OUTPUT as i64, From::Guess));
        let can = own
            .can()
            .or(row.map(|m| m.can).unwrap_or_default())
            .or(twins.iter().fold(Abilities::default(), |a, m| a.or(m.can)))
            .or(doc.map_or(Abilities::default(), |k| Abilities {
                vision: Some(k.vision),
                tools: Some(k.tools),
                thinking: None,
                images: k.images.then_some(true),
            }))
            .or(Abilities {
                images: (self.openai.iter().any(|p| p == provider) && providers::draws(model))
                    .then_some(true),
                ..Default::default()
            });
        Limits {
            context,
            context_from,
            // What its maker says about the whole window only holds for the whole window.
            input: doc.filter(|k| k.context == context).and_then(|k| k.input),
            output: match doc.and_then(|k| k.output) {
                Some(most) if output_from != From::You => output.min(most),
                _ => output,
            },
            output_from,
            can,
        }
    }
}

fn first(from: &[(Option<i64>, From)]) -> Option<(i64, From)> {
    from.iter().find_map(|(n, f)| n.map(|n| (n, *f)))
}

fn change(
    store: &Store,
    pref: &str,
    f: impl FnOnce(&mut Map<String, Value>),
) -> Result<(), String> {
    let mut map = store
        .prefs()
        .unwrap_or_default()
        .get(pref)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    f(&mut map);
    let v = if map.is_empty() {
        Value::Null
    } else {
        json!(map)
    };
    store.set_pref(pref, &v)
}

/// Change the owner's settings for one model: the fields in `b` that belong to [`Own`], null
/// for "as the provider says". A new window makes what refusals taught old news.
pub(crate) fn set_own(store: &Store, key: &str, b: &Value) -> Result<(), String> {
    let mut v = json!(Table::load(store).own(key));
    for f in ["context", "output", "vision", "tools", "thinking", "images"] {
        if let Some(x) = b.get(f) {
            v[f] = x.clone();
        }
    }
    let own: Own = serde_json::from_value(v)
        .map_err(|_| "limits are whole numbers of tokens, abilities true or false".to_string())?;
    if own.context.is_some_and(|n| !CONTEXT_RANGE.contains(&n)) {
        return Err("the context limit is between 2,000 and 20,000,000 tokens".into());
    }
    if own.output.is_some_and(|n| !OUTPUT_RANGE.contains(&n)) {
        return Err("the reply limit is between 64 and 1,000,000 tokens".into());
    }
    change(store, OWN, |m| {
        if own == Own::default() {
            m.remove(key);
        } else {
            m.insert(key.into(), json!(own));
        }
    })?;
    if b.get("context").is_some() {
        change(store, LEARNED, |m| {
            m.remove(key);
        })?;
    }
    Ok(())
}

/// A provider is gone: so are its models' settings.
pub(crate) fn forget_provider(store: &Store, provider: &str) {
    let mine = format!("{provider}/");
    for pref in [OWN, LEARNED] {
        let _ = change(store, pref, |m| m.retain(|k, _| !k.starts_with(&mine)));
    }
}

/// Remember the window a provider named when it refused a longer request.
pub(crate) fn learn(store: &Store, key: &str, tokens: i64) {
    let _ = change(store, LEARNED, |m| {
        m.insert(key.into(), json!(tokens.max(*CONTEXT_RANGE.start())));
    });
}

/// Whether an error says the request was too long for the model, and the window it names.
pub(crate) fn too_long(err: &str) -> Option<Option<i64>> {
    let e = err.to_ascii_lowercase();
    let says = [
        "context_length_exceeded",
        "context length",
        "context window",
        "prompt is too long",
        "input token count",
        "maximum number of tokens",
        "exceeds the available context",
    ];
    if !says.iter().any(|w| e.contains(w)) {
        return None;
    }
    // "maximum context length is 128000 tokens", "210000 tokens > 200000 maximum",
    // "exceeds the maximum number of tokens allowed (1048576)": the limit is the smallest
    // figure that could be a window.
    let mut figures: Vec<i64> = Vec::new();
    let mut digits = String::new();
    for c in e.replace(',', "").chars().chain([' ']) {
        if c.is_ascii_digit() {
            digits.push(c);
        } else if let Ok(n) = std::mem::take(&mut digits).parse() {
            figures.push(n);
        }
    }
    Some(figures.into_iter().filter(|n| *n >= 2_048).min())
}

#[cfg(test)]
mod tests {
    use super::*;
    use memora_state::assistant::ListedModel;

    fn store() -> Store {
        let s = Store::open_memory().unwrap();
        for p in ["openai", "router"] {
            s.save_provider(
                p,
                "custom",
                p,
                "https://example.com/v1",
                "chat",
                None,
                true,
                1,
            )
            .unwrap();
        }
        s
    }

    fn list(s: &Store, provider: &str, model: &str, context: Option<i64>) {
        let m = ListedModel {
            id: model.into(),
            context_window: context,
            ..Default::default()
        };
        s.replace_fetched(provider, &[m]).unwrap();
    }

    fn context(s: &Store, provider: &str, model: &str) -> (i64, From) {
        let l = Table::load(s).of(provider, model);
        (l.context, l.context_from)
    }

    #[test]
    fn the_best_source_wins() {
        let s = store();
        list(&s, "openai", "gpt-6-luna", None);
        assert_eq!(
            context(&s, "openai", "gpt-6-luna"),
            (1_050_000, From::Known)
        );
        // The same model behind a router that says less.
        list(&s, "router", "openai/gpt-6-luna:free", Some(256_000));
        assert_eq!(context(&s, "openai", "gpt-6-luna"), (256_000, From::Twin));
        assert_eq!(
            context(&s, "router", "openai/gpt-6-luna:free"),
            (256_000, From::Provider)
        );
        set_own(&s, "openai/gpt-6-luna", &json!({"context": 400_000})).unwrap();
        assert_eq!(context(&s, "openai", "gpt-6-luna"), (400_000, From::You));
        // The other provider's model keeps its own.
        assert_eq!(
            context(&s, "router", "openai/gpt-6-luna:free").1,
            From::Provider
        );
    }

    #[test]
    fn a_setting_outlives_a_refresh_and_a_missing_model() {
        let s = store();
        list(&s, "router", "m", Some(8_000));
        set_own(&s, "router/m", &json!({"context": 64_000, "vision": false})).unwrap();
        list(&s, "router", "other", None);
        list(&s, "router", "m", Some(8_000));
        let l = Table::load(&s).of("router", "m");
        assert_eq!((l.context, l.can.vision), (64_000, Some(false)));
        set_own(&s, "router/m", &json!({"context": null})).unwrap();
        assert_eq!(context(&s, "router", "m"), (8_000, From::Provider));
        forget_provider(&s, "router");
        assert_eq!(Table::load(&s).own("router/m"), Own::default());
    }

    #[test]
    fn a_refusal_teaches_the_window_until_the_owner_sets_one() {
        let s = store();
        assert_eq!(
            context(&s, "router", "alias"),
            (DEFAULT_CONTEXT, From::Guess)
        );
        learn(&s, "router/alias", 128_000);
        assert_eq!(context(&s, "router", "alias"), (128_000, From::Refused));
        set_own(&s, "router/alias", &json!({"context": 200_000})).unwrap();
        assert_eq!(context(&s, "router", "alias"), (200_000, From::You));
    }

    #[test]
    fn models_are_matched_by_their_longest_documented_start() {
        let context = |m: &str| documented(&bare(m)).map(|k| k.context);
        assert_eq!(context("gpt-5.4-mini-2026-03-17"), Some(400_000));
        assert_eq!(context("gpt-5.4"), Some(1_050_000));
        assert_eq!(context("openai/gpt-6.1-sol"), Some(1_050_000));
        assert_eq!(context("GPT-4o-mini"), Some(128_000));
        assert_eq!(context("gpt-60"), None);
        assert!(!documented("o3-mini").unwrap().vision);
        assert!(documented("gemini-3-pro-image").unwrap().images);
    }

    #[test]
    fn reads_the_window_out_of_a_refusal() {
        for (e, want) in [
            ("the provider answered 400: This model's maximum context length is 128000 tokens. However, your messages resulted in 130512 tokens.", Some(Some(128_000))),
            ("the provider answered 400: prompt is too long: 210,512 tokens > 200,000 maximum", Some(Some(200_000))),
            ("Your input exceeds the context window of this model.", Some(None)),
            ("the provider answered 429: too many requests", None),
        ] {
            assert_eq!(too_long(e), want, "{e}");
        }
    }

    #[test]
    fn refuses_settings_that_make_no_sense() {
        let s = store();
        for b in [
            json!({"context": 10}),
            json!({"output": 1}),
            json!({"vision": "yes"}),
        ] {
            assert!(set_own(&s, "router/m", &b).is_err(), "{b}");
        }
    }
}
