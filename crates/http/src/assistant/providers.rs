//! Provider adapters for Mnemo: OpenAI Chat Completions, OpenAI Responses, Anthropic
//! Messages, and any OpenAI-compatible endpoint (custom). Each streams one model turn,
//! calling `on_text` for every piece of reply text, and returns the whole turn: its
//! text, the tool calls it asked for and the tokens it used.

use memora_state::assistant::{Abilities, ListedModel};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read};
use std::time::Duration;

/// One message of the provider-neutral history.
#[derive(Debug, Clone)]
pub enum Msg {
    User(String),
    /// A user turn with pictures the model should see (their bytes are filled in just
    /// before the request; `data` empty means not loaded).
    UserImages {
        text: String,
        images: Vec<Img>,
    },
    Assistant {
        text: String,
        calls: Vec<ToolCall>,
        /// The provider's own content blocks for this reply (Anthropic: thinking, text and
        /// tool_use in order), replayed verbatim so thinking stays valid across tool calls.
        raw: Option<Value>,
    },
    Tool {
        call_id: String,
        name: String,
        output: String,
    },
}

#[derive(Debug, Clone)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
    /// Asked for through `use_tool`; the history shows it the way the model wrote it.
    pub via: bool,
}

#[derive(Debug, Clone)]
pub struct ToolDef {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

/// Where and how to call: the provider's kind, API style, base URL and key.
#[derive(Debug, Clone)]
pub struct Endpoint {
    pub kind: String,
    pub style: String,
    pub base_url: String,
    pub api_key: String,
    /// Certificates the owner trusts for this address, besides the public ones (PEM).
    pub ca: String,
    /// They count for this server only: no redirect is followed.
    pub ca_bound: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Options {
    pub temperature: Option<f64>,
    pub max_output: Option<u64>,
    /// Ask for the model's thinking (summaries) where the provider offers it.
    pub think: bool,
    /// How hard the model thinks (see [`Options::set_level`]); `None` = the model's own default.
    pub effort: Option<String>,
}

/// Models that refused an effort field: asked without one from then on.
fn no_effort() -> &'static std::sync::Mutex<std::collections::HashSet<String>> {
    static SET: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> =
        std::sync::OnceLock::new();
    SET.get_or_init(Default::default)
}

fn takes_effort(model: &str) -> bool {
    !no_effort().lock().is_ok_and(|s| s.contains(model))
}

fn refuse_effort(model: &str) {
    if let Ok(mut s) = no_effort().lock() {
        s.insert(model.to_string());
    }
}

/// Whether a model can think (so the chat offers a thinking level): Claude models from 3.7
/// on, OpenAI's reasoning models, and the open reasoning models known by name. A model that
/// refused the thinking field is left out.
pub fn can_think(kind: &str, style: &str, model: &str) -> bool {
    if !thinks(model) {
        return false;
    }
    let m = model
        .rsplit('/')
        .next()
        .unwrap_or(model)
        .to_ascii_lowercase();
    if kind == "anthropic" || style == "messages" || m.starts_with("claude") {
        return !(m.starts_with("claude-3-") && !m.starts_with("claude-3-7"))
            && !m.starts_with("claude-2")
            && !m.starts_with("claude-instant");
    }
    if reasoning_model(&m) {
        return true;
    }
    [
        "think",
        "reason",
        "-r1",
        "r1-",
        "qwq",
        "qwen3",
        "deepseek",
        "gemini-2.5",
        "gemini-3",
        "grok-3-mini",
        "grok-4",
        "glm-4.5",
        "glm-4.6",
        "glm-5",
        "magistral",
        "minimax-m",
        "kimi-k2",
        "gpt-oss",
        "o3",
        "o4",
        "sonar-reasoning",
        "phi-4-reasoning",
        "nemotron",
    ]
    .iter()
    .any(|k| m.contains(k))
}

/// Whether the chat offers a thinking level for a model. Claude models go by name (old ones
/// cannot think). Anything else may sit behind a router alias whose name says nothing, so it
/// gets the level until its provider refuses both the effort and the thinking fields.
pub fn may_think(kind: &str, style: &str, model: &str) -> bool {
    let m = model
        .rsplit('/')
        .next()
        .unwrap_or(model)
        .to_ascii_lowercase();
    if kind == "anthropic" || style == "messages" || m.starts_with("claude") {
        return can_think(kind, style, model);
    }
    can_think(kind, style, model) || takes_effort(model) || thinks(model)
}

/// Every thinking level the chat knows, in order.
pub const THINK_LEVELS: &[&str] = &["auto", "off", "low", "medium", "high", "xhigh", "max"];

impl Options {
    /// Take the owner's thinking level as this model has it: the nearest level it takes, and
    /// `none` for off where the model can be told not to think.
    pub fn set_level(&mut self, ep: &Endpoint, model: &str, level: &str) {
        let level = fit_level(&ep.kind, &ep.style, model, level);
        self.think = level != "off";
        self.effort = match level.as_str() {
            "auto" => None,
            "off" => reasoning_model(model).then(|| NO_EFFORT.to_string()),
            _ => Some(level),
        };
    }
}

impl Options {
    /// As little thinking as this model can do, for an answer that has to come now. `thinker`:
    /// it was seen thinking, so a model this does not know by name is asked for a low level.
    pub fn set_least(&mut self, ep: &Endpoint, model: &str, thinker: bool) {
        let known = think_levels(&ep.kind, &ep.style, model);
        let claude = ep.kind == "anthropic" || ep.style == "messages";
        let level = match known {
            Some(l) if l.contains(&"off") => "off",
            Some(l) if l.contains(&"low") => "low",
            Some(_) => "auto",
            None if thinker && !claude && takes_effort(model) => "low",
            None => "off",
        };
        self.set_level(ep, model, level);
    }
}

/// OpenAI's word for "do not think".
const NO_EFFORT: &str = "none";

/// A GPT model's version: `gpt-6.1-terra` is (6, 1), `gpt-5-mini` is (5, 0).
fn gpt_version(m: &str) -> Option<(u32, u32)> {
    let v = m.strip_prefix("gpt-")?.split('-').next()?;
    let (major, minor) = v.split_once('.').unwrap_or((v, "0"));
    Some((major.parse().ok()?, minor.parse().ok()?))
}

/// The levels of an OpenAI reasoning model, from its page in OpenAI's model list. A newer model
/// than those gets no off: one that cannot stop thinking refuses `none`.
fn openai_levels(m: &str) -> &'static [&'static str] {
    let v = gpt_version(m).unwrap_or((0, 0));
    if m.contains("-pro") {
        return if v >= (5, 2) {
            &["auto", "medium", "high", "xhigh"]
        } else {
            &["auto", "high"]
        };
    }
    let off = match v {
        (5, minor) => (1..=6).contains(&minor) && !m.contains("codex"),
        (6, minor) => {
            m.contains("luna") || m.contains("terra") || (minor == 0 && m.contains("sol"))
        }
        _ => false,
    };
    match (off, v >= (5, 2), v >= (5, 6)) {
        (true, _, true) => THINK_LEVELS,
        (true, true, _) => &["auto", "off", "low", "medium", "high", "xhigh"],
        (true, ..) => &["auto", "off", "low", "medium", "high"],
        (_, _, true) => &["auto", "low", "medium", "high", "xhigh", "max"],
        (_, true, _) => &["auto", "low", "medium", "high", "xhigh"],
        _ => &["auto", "low", "medium", "high"],
    }
}

/// The thinking levels a model takes, from what its maker documents (model lists say whether a
/// model reasons, not which levels it takes, so this goes by the model's name, behind any router
/// prefix). `None` = nothing narrower is known: auto, off, low, medium and high.
///
/// - Claude 3.7 and later: thinking on or off, with a budget (every level).
/// - OpenAI reasoning models: see [`openai_levels`]; gpt-oss takes low, medium and high, no off.
/// - Gemini 2.5 / 3 Pro: a thinking budget that cannot be zero (no off); Flash can.
/// - Grok 3 mini: `reasoning_effort` low or high only; Grok 4 always reasons, no control.
/// - DeepSeek R1 / reasoner, QwQ, Magistral, Sonar Reasoning, Phi-4 reasoning: always think,
///   with no level to pick.
pub fn think_levels(kind: &str, style: &str, model: &str) -> Option<&'static [&'static str]> {
    let m = model
        .rsplit('/')
        .next()
        .unwrap_or(model)
        .to_ascii_lowercase();
    let m = m.split(':').next().unwrap_or(&m);
    if kind == "anthropic" || style == "messages" || m.starts_with("claude") {
        return None;
    }
    const NO_OFF: &[&str] = &["auto", "low", "medium", "high"];
    const FIXED: &[&str] = &["auto"];
    if m.starts_with("gpt-oss") {
        return Some(NO_OFF);
    }
    if reasoning_model(m) {
        return Some(openai_levels(m));
    }
    if m.starts_with("gemini-2.5-pro") || (m.starts_with("gemini-3") && m.contains("pro")) {
        return Some(NO_OFF);
    }
    if m.starts_with("grok-3-mini") {
        return Some(&["auto", "low", "high"]);
    }
    if m.starts_with("grok-4") && !m.contains("fast") {
        return Some(FIXED);
    }
    let fixed = [
        "deepseek-r1",
        "deepseek-reasoner",
        "qwq",
        "magistral",
        "sonar-reasoning",
        "phi-4-reasoning",
    ];
    if fixed.iter().any(|k| m.starts_with(k)) || m.ends_with("-r1") {
        return Some(FIXED);
    }
    None
}

/// The owner's thinking level fitted to what the model takes: a level it lacks becomes the
/// nearest one it has (off falls back to the model's own default).
fn fit_level(kind: &str, style: &str, model: &str, level: &str) -> String {
    let ok = think_levels(kind, style, model).unwrap_or(&["auto", "off", "low", "medium", "high"]);
    if ok.contains(&level) {
        return level.to_string();
    }
    let near: &[&str] = match level {
        "medium" => &["high", "low"],
        "low" => &["medium", "high"],
        "high" => &["medium", "low"],
        "xhigh" => &["max", "high", "medium", "low"],
        "max" => &["xhigh", "high", "medium", "low"],
        _ => &[],
    };
    near.iter()
        .find(|l| ok.contains(l))
        .map_or("auto", |l| l)
        .to_string()
}

/// What streams out of a reply: its text, and the model's thinking where it shows it.
pub enum Stream<'a> {
    Text(&'a str),
    Think(&'a str),
    /// The answer came out broken and is asked for again: what it wrote so far is void.
    Again,
}

/// Models that refused a thinking or reasoning field: asked without it from then on.
fn no_think() -> &'static std::sync::Mutex<std::collections::HashSet<String>> {
    static SET: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> =
        std::sync::OnceLock::new();
    SET.get_or_init(Default::default)
}

fn thinks(model: &str) -> bool {
    !no_think().lock().is_ok_and(|s| s.contains(model))
}

fn refuse_thinking(model: &str) {
    if let Ok(mut s) = no_think().lock() {
        s.insert(model.to_string());
    }
}

/// Servers speaking Anthropic's API that refused its cache field, by address.
fn no_cache() -> &'static std::sync::Mutex<std::collections::HashSet<String>> {
    static SET: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> =
        std::sync::OnceLock::new();
    SET.get_or_init(Default::default)
}

fn takes_cache(ep: &Endpoint) -> bool {
    !no_cache().lock().is_ok_and(|s| s.contains(&ep.base_url))
}

fn refuse_cache(ep: &Endpoint) {
    if let Ok(mut s) = no_cache().lock() {
        s.insert(ep.base_url.clone());
    }
}

/// Models an OpenAI-style server only answers on the Responses API, by server and model.
fn on_responses() -> &'static std::sync::Mutex<std::collections::HashSet<(String, String)>> {
    static SET: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<(String, String)>>> =
        std::sync::OnceLock::new();
    SET.get_or_init(Default::default)
}

/// Chat Completions refused the request and named the Responses API as the place for it (newer
/// OpenAI models take tools together with thinking only there).
fn wants_responses(err: &str) -> bool {
    let e = err.to_ascii_lowercase();
    (e.contains("answered 400") || e.contains("answered 404")) && e.contains("v1/responses")
}

/// A 400 that names a field we sent for thinking or reasoning.
fn rejects_field(err: &str, field: &str) -> bool {
    let e = err.to_ascii_lowercase();
    e.contains("answered 400") && e.contains(field) && !e.contains("signature")
}

#[derive(Debug, Clone, Default)]
pub struct Turn {
    pub text: String,
    pub calls: Vec<ToolCall>,
    /// Everything sent, the part the provider read from its cache included.
    pub input_tokens: Option<u64>,
    pub cached_tokens: Option<u64>,
    /// Everything written, thinking included.
    pub output_tokens: Option<u64>,
    pub thinking_tokens: Option<u64>,
    /// The thinking the provider showed (summaries), for the chat view.
    pub thinking: String,
    /// The provider's own content blocks (see `Msg::Assistant::raw`).
    pub raw: Option<Value>,
    /// Broken answers asked for again before this one (see `run_step`): they cost tokens too.
    pub spoiled: Vec<Turn>,
    /// Every try came out broken; this turn is empty.
    pub broken: bool,
}

/// The base URL a provider kind uses when none is given.
pub fn default_base(kind: &str) -> &'static str {
    match kind {
        "anthropic" => "https://api.anthropic.com/v1",
        "openai" => "https://api.openai.com/v1",
        // An OpenAI-compatible server has no default: the owner gives its address.
        _ => "",
    }
}

/// The type's name, for a provider saved without one.
pub fn kind_name(kind: &str) -> &'static str {
    match kind {
        "anthropic" => "Anthropic",
        "openai" => "OpenAI",
        _ => "OpenAI-compatible",
    }
}

thread_local! {
    /// How long a read may wait on this thread (seconds); see [`with_read_timeout`].
    static READ_SECS: std::cell::Cell<u64> = const { std::cell::Cell::new(180) };
}

/// Run `f` with a shorter wait for the provider's answer (a request with pictures to a model
/// that cannot take them may hang until a proxy gives up; better to find out sooner).
pub fn with_read_timeout<T>(secs: u64, f: impl FnOnce() -> T) -> T {
    let before = READ_SECS.with(|c| c.replace(secs));
    let out = f();
    READ_SECS.with(|c| c.set(before));
    out
}

/// How long a read may wait on this thread, to hand to another one.
pub fn read_timeout() -> u64 {
    READ_SECS.with(|c| c.get())
}

fn builder() -> ureq::AgentBuilder {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(READ_SECS.with(|c| c.get())))
        .user_agent(concat!("Memora/", env!("CARGO_PKG_VERSION")))
}

/// Connections to a provider. Its own certificates count for its address only: with some set,
/// a redirect is not followed, since it could lead elsewhere.
fn agent(ep: &Endpoint) -> ureq::Agent {
    if ep.ca.is_empty() {
        return builder().build();
    }
    match crate::outbound::trusting(&ep.ca) {
        Ok(tls) if ep.ca_bound => builder().redirects(0).tls_config(tls).build(),
        Ok(tls) => builder().tls_config(tls).build(),
        // They were checked when saved. Without them the connection fails with the reason.
        Err(e) => {
            tracing::warn!("the provider's certificate is not used: {e}");
            builder().build()
        }
    }
}

/// For a file the provider links to: its certificates only when the link stays on its server.
fn by_link(ep: &Endpoint, link: &str) -> ureq::Agent {
    let origin = |u: &str| url::Url::parse(u).ok().map(|u| u.origin());
    if origin(link).is_some_and(|o| Some(o) == origin(&ep.base_url)) {
        agent(ep)
    } else {
        builder().build()
    }
}

fn url(ep: &Endpoint, path: &str) -> String {
    format!(
        "{}/{}",
        ep.base_url.trim_end_matches('/'),
        path.trim_start_matches('/')
    )
}

fn authed(ep: &Endpoint, req: ureq::Request) -> ureq::Request {
    if ep.kind == "anthropic" {
        req.set("x-api-key", &ep.api_key)
            .set("anthropic-version", "2023-06-01")
    } else if ep.api_key.is_empty() {
        req
    } else {
        req.set("Authorization", &format!("Bearer {}", ep.api_key))
    }
}

/// An error body made short and readable: an HTML error page (a proxy's 502, say) becomes
/// its title, whatever wrapped it stays, spaces are folded and the length is capped.
pub(crate) fn condense_error(msg: &str) -> String {
    let low = msg.to_ascii_lowercase();
    let mut out = msg.to_string();
    if let Some(start) = ["<!doctype", "<html"]
        .iter()
        .filter_map(|t| low.find(t))
        .min()
    {
        let end = low
            .rfind("</html>")
            .map(|i| i + "</html>".len())
            .unwrap_or(msg.len());
        let page = &low[start..end];
        let title = page
            .find("<title>")
            .and_then(|a| page[a + 7..].find("</title>").map(|b| (a + 7, a + 7 + b)))
            .map(|(a, b)| msg[start + a..start + b].trim().to_string())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| "an HTML error page".to_string());
        out = format!("{}{}{}", &msg[..start], title, &msg[end..]);
    }
    let folded = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if folded.chars().count() > 400 {
        folded.chars().take(400).collect::<String>() + "…"
    } else {
        folded
    }
}

/// The error a failed call reads as: the provider's own message when it sent one.
fn call_error(e: ureq::Error) -> String {
    match e {
        ureq::Error::Status(code, resp) => {
            let body = resp.into_string().unwrap_or_default();
            let msg = serde_json::from_str::<Value>(&body)
                .ok()
                .and_then(|v| {
                    v["error"]["message"]
                        .as_str()
                        .or_else(|| v["error"].as_str())
                        .or_else(|| v["message"].as_str())
                        .map(str::to_string)
                })
                .unwrap_or_else(|| body.clone());
            format!("the provider answered {code}: {}", condense_error(&msg))
        }
        ureq::Error::Transport(t) => reach_error(&t.to_string()),
    }
}

/// Why there was no connection, with the way out when it is the certificate.
fn reach_error(e: &str) -> String {
    format!(
        "could not reach the provider: {}",
        crate::outbound::untrusted(e).unwrap_or(e)
    )
}

fn media_only(ep: &Endpoint, what: &str) -> Result<(), String> {
    if ep.kind == "anthropic" || ep.style == "messages" {
        return Err(format!(
            "this provider has no {what} API; pick a model from an OpenAI or OpenAI-compatible provider"
        ));
    }
    Ok(())
}

fn read_body(resp: ureq::Response, max: u64) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let mut out = Vec::new();
    resp.into_reader()
        .take(max)
        .read_to_end(&mut out)
        .map_err(|e| format!("the provider's answer broke off: {e}"))?;
    Ok(out)
}

/// A picture made by an OpenAI-style image model (`images/generations`): its bytes.
pub fn image(ep: &Endpoint, model: &str, prompt: &str, size: &str) -> Result<Vec<u8>, String> {
    media_only(ep, "image")?;
    let resp = authed(ep, agent(ep).post(&url(ep, "images/generations")))
        .set("Content-Type", "application/json")
        .send_string(&json!({"model": model, "prompt": prompt, "n": 1, "size": size}).to_string())
        .map_err(call_error)?;
    let v: Value = serde_json::from_slice(&read_body(resp, 64 * 1_048_576)?)
        .map_err(|_| "the image model did not answer with JSON".to_string())?;
    let d = &v["data"][0];
    let decode = |b: &str| {
        let clean: String = b.chars().filter(|c| !c.is_whitespace()).collect();
        crate::oauth::base64_decode(&clean)
            .ok_or_else(|| "the image model sent a broken picture".to_string())
    };
    if let Some(b) = d["b64_json"].as_str() {
        return decode(b);
    }
    if let Some(u) = d["url"].as_str() {
        if let Some(rest) = u.strip_prefix("data:") {
            return decode(rest.split_once(',').map(|x| x.1).unwrap_or(""));
        }
        if !u.starts_with("https://") && !u.starts_with("http://") {
            return Err("the image model sent no picture".into());
        }
        let r = by_link(ep, u).get(u).call().map_err(call_error)?;
        return read_body(r, 32 * 1_048_576);
    }
    Err("the image model sent no picture".into())
}

/// OpenAI's chat models from GPT-5.4 on make pictures with the Responses API's own tool.
pub fn draws(model: &str) -> bool {
    let m = model.to_ascii_lowercase();
    gpt_version(&m).is_some_and(|v| v >= (5, 4)) && !m.contains("codex")
}

/// A picture made by an OpenAI chat model itself, through its image tool: its bytes.
pub fn draw(ep: &Endpoint, model: &str, prompt: &str, size: &str) -> Result<Vec<u8>, String> {
    let body = json!({
        "model": model,
        "input": prompt,
        "tools": [{"type": "image_generation", "size": size}],
        "tool_choice": {"type": "image_generation"},
        "store": false,
    });
    let resp = authed(ep, agent(ep).post(&url(ep, "responses")))
        .set("Content-Type", "application/json")
        .send_string(&body.to_string())
        .map_err(call_error)?;
    let v: Value = serde_json::from_slice(&read_body(resp, 64 * 1_048_576)?)
        .map_err(|_| "the model did not answer with JSON".to_string())?;
    v["output"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|o| o["type"] == "image_generation_call")
        .find_map(|o| crate::oauth::base64_decode(o["result"].as_str()?))
        .ok_or_else(|| "the model made no picture".to_string())
}

/// Text read aloud by an OpenAI-style speech model (`audio/speech`): `(bytes, media type)`.
pub fn speech(
    ep: &Endpoint,
    model: &str,
    voice: &str,
    text: &str,
) -> Result<(Vec<u8>, String), String> {
    media_only(ep, "speech")?;
    let resp = authed(ep, agent(ep).post(&url(ep, "audio/speech")))
        .set("Content-Type", "application/json")
        .send_string(
            &json!({"model": model, "input": text, "voice": voice, "response_format": "mp3"})
                .to_string(),
        )
        .map_err(call_error)?;
    let mime = resp
        .header("content-type")
        .filter(|m| m.starts_with("audio/"))
        .unwrap_or("audio/mpeg")
        .to_string();
    Ok((read_body(resp, 32 * 1_048_576)?, mime))
}

/// A recording written out by an OpenAI-style transcription model (`audio/transcriptions`).
pub fn transcribe(ep: &Endpoint, model: &str, audio: &[u8], mime: &str) -> Result<String, String> {
    media_only(ep, "transcription")?;
    let ext = match mime {
        "audio/mpeg" | "audio/mp3" => "mp3",
        "audio/mp4" | "audio/m4a" | "audio/x-m4a" | "audio/aac" => "m4a",
        "audio/ogg" => "ogg",
        "audio/wav" | "audio/x-wav" | "audio/wave" => "wav",
        _ => "webm",
    };
    let boundary: String = format!("memora{}", memora_gateway::generate_key())
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(40)
        .collect();
    let mut body = Vec::with_capacity(audio.len() + 512);
    let model = model.replace(['\r', '\n', '"'], "");
    for (k, v) in [("model", model.as_str()), ("response_format", "json")] {
        body.extend_from_slice(
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n")
                .as_bytes(),
        );
    }
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"speech.{ext}\"\r\nContent-Type: {mime}\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(audio);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let resp = authed(ep, agent(ep).post(&url(ep, "audio/transcriptions")))
        .set(
            "Content-Type",
            &format!("multipart/form-data; boundary={boundary}"),
        )
        .send_bytes(&body)
        .map_err(call_error)?;
    let raw = read_body(resp, 4 * 1_048_576)?;
    let text = serde_json::from_slice::<Value>(&raw)
        .ok()
        .and_then(|v| v["text"].as_str().map(str::to_string))
        .unwrap_or_else(|| String::from_utf8_lossy(&raw).to_string());
    Ok(text.trim().to_string())
}

/// The first whole number found at any of these paths (`a.b` = nested field).
fn first_int(m: &Value, paths: &[&str]) -> Option<i64> {
    paths.iter().find_map(|p| {
        let mut v = m;
        for k in p.split('.') {
            v = v.get(k)?;
        }
        v.as_i64()
            .or_else(|| v.as_f64().map(|f| f as i64))
            .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
            .filter(|n| *n > 0)
    })
}

/// What a model list says a model can do. OpenRouter: `architecture` and
/// `supported_parameters`; DeepSeek: `input_modalities`; Mistral and Anthropic: `capabilities`.
fn abilities(m: &Value) -> Abilities {
    let lists = |paths: &[&str], word: &str| {
        paths
            .iter()
            .find_map(|p| m.pointer(p)?.as_array())
            .map(|a| a.iter().any(|v| v.as_str() == Some(word)))
    };
    let says = |paths: &[&str]| paths.iter().find_map(|p| m.pointer(p)?.as_bool());
    const IN: &[&str] = &["/architecture/input_modalities", "/input_modalities"];
    const OUT: &[&str] = &["/architecture/output_modalities", "/output_modalities"];
    Abilities {
        vision: lists(IN, "image").or_else(|| {
            says(&[
                "/capabilities/vision",
                "/capabilities/image_input/supported",
            ])
        }),
        tools: lists(&["/supported_parameters"], "tools")
            .or_else(|| says(&["/capabilities/function_calling"])),
        thinking: lists(&["/supported_parameters"], "reasoning")
            .or_else(|| says(&["/capabilities/thinking/supported"])),
        images: lists(OUT, "image"),
    }
}

/// One model from a provider's standard model list (`GET <base>/models`).
fn listed(m: &Value) -> Option<ListedModel> {
    let id = m["id"]
        .as_str()
        .or_else(|| m["name"].as_str())?
        .trim()
        .to_string();
    if id.is_empty() {
        return None;
    }
    let label = m["display_name"]
        .as_str()
        .or_else(|| m["name"].as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    Some(ListedModel {
        label: if label == id { String::new() } else { label },
        // Anthropic: max_input_tokens; OpenRouter/Together: context_length; Groq:
        // context_window; Mistral/LM Studio: max_context_length; vLLM: max_model_len.
        context_window: first_int(
            m,
            &[
                "max_input_tokens",
                "context_length",
                "context_window",
                "max_context_length",
                "max_model_len",
                "top_provider.context_length",
                "limits.context",
                "input_token_limit",
            ],
        ),
        can: abilities(m),
        // Anthropic: max_tokens; Groq/OpenRouter: max_completion_tokens.
        max_output: first_int(
            m,
            &[
                "max_tokens",
                "max_completion_tokens",
                "max_output_tokens",
                "top_provider.max_completion_tokens",
                "output_token_limit",
                "limits.output",
            ],
        ),
        id,
    })
}

/// Every model the provider lists, with the context window and reply limit it reports.
pub fn list_models(ep: &Endpoint) -> Result<Vec<ListedModel>, String> {
    let mut out: Vec<ListedModel> = Vec::new();
    let mut after: Option<String> = None;
    // Anthropic pages its list (`limit`, `has_more`, `after_id`); others answer at once.
    for _ in 0..20 {
        let mut path = if ep.kind == "anthropic" {
            "models?limit=1000".to_string()
        } else {
            "models".to_string()
        };
        if let Some(a) = &after {
            path.push_str(&format!("&after_id={a}"));
        }
        let resp = authed(ep, agent(ep).get(&url(ep, &path)))
            .call()
            .map_err(call_error)?;
        let v: Value = serde_json::from_reader(resp.into_reader().take(8 << 20))
            .map_err(|e| format!("the model list is not JSON: {e}"))?;
        let items = v["data"]
            .as_array()
            .or_else(|| v["models"].as_array())
            .cloned()
            .unwrap_or_default();
        out.extend(items.iter().filter_map(listed));
        let more = v["has_more"].as_bool() == Some(true);
        after = v["last_id"].as_str().map(str::to_string);
        if ep.kind != "anthropic" || !more || after.is_none() {
            break;
        }
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out.dedup_by(|a, b| a.id == b.id);
    Ok(out)
}

/// What a turn that stayed broken is reported as.
pub const BROKEN: &str =
    "The model sent an empty or broken answer. Try again, or pick another model.";

/// How often a broken answer is asked for again.
const BROKEN_TRIES: usize = 2;

/// Whether the reply under way (since the owner's last message) has given something already,
/// words or notes to open: then a model may end it without another word.
fn said(history: &[Msg]) -> bool {
    history
        .iter()
        .rev()
        .take_while(|m| !matches!(m, Msg::User(_) | Msg::UserImages { .. }))
        .any(|m| {
            matches!(m, Msg::Assistant { text, calls, .. }
                if !text.trim().is_empty() || calls.iter().any(|c| c.name == super::SHOW_ITEMS))
        })
}

/// One step of a reply: like `run`, and asked again when the model wrote its tool call as text
/// or nothing at all, which would end the reply without an answer.
pub fn run_step(
    ep: &Endpoint,
    model: &str,
    system: &str,
    history: &[Msg],
    tools: &[ToolDef],
    opts: &Options,
    on: &mut dyn FnMut(Stream) -> bool,
) -> Result<Turn, String> {
    let quiet_end = said(history);
    let mut spoiled = Vec::new();
    loop {
        let (mut turn, leaked) = run_clean(ep, model, system, history, tools, opts, on)?;
        let empty = turn.text.trim().is_empty();
        let bad =
            turn.calls.is_empty() && (leaked.text || (empty && (leaked.thinking || !quiet_end)));
        if !bad || (!empty && spoiled.len() >= BROKEN_TRIES) {
            turn.spoiled = spoiled;
            return Ok(turn);
        }
        spoiled.push(turn);
        if spoiled.len() > BROKEN_TRIES {
            return Ok(Turn {
                spoiled,
                broken: true,
                ..Default::default()
            });
        }
        if !on(Stream::Again) {
            return Err("stopped".into());
        }
    }
}

/// Run one model turn with streaming.
pub fn run(
    ep: &Endpoint,
    model: &str,
    system: &str,
    history: &[Msg],
    tools: &[ToolDef],
    opts: &Options,
    on: &mut dyn FnMut(Stream) -> bool,
) -> Result<Turn, String> {
    run_clean(ep, model, system, history, tools, opts, on).map(|(turn, _)| turn)
}

/// Where a turn broke off in a tool call written as text.
#[derive(Default)]
struct Leaked {
    text: bool,
    thinking: bool,
}

/// A turn without the tool markup its model may have written as text, and where it did.
fn run_clean(
    ep: &Endpoint,
    model: &str,
    system: &str,
    history: &[Msg],
    tools: &[ToolDef],
    opts: &Options,
    on: &mut dyn FnMut(Stream) -> bool,
) -> Result<(Turn, Leaked), String> {
    let (mut text, mut think) = (MarkupCut::default(), MarkupCut::default());
    let mut turn = run_raw(ep, model, system, history, tools, opts, &mut |part| {
        let (piece, thinking) = match part {
            Stream::Text(t) => (text.feed(t), false),
            Stream::Think(t) => (think.feed(t), true),
            Stream::Again => return on(Stream::Again),
        };
        if piece.is_empty() {
            true
        } else if thinking {
            on(Stream::Think(&piece))
        } else {
            on(Stream::Text(&piece))
        }
    })?;
    let mut leaked = Leaked::default();
    for (cut, whole, thinking, broke) in [
        (&mut think, &mut turn.thinking, true, &mut leaked.thinking),
        (&mut text, &mut turn.text, false, &mut leaked.text),
    ] {
        match cut.finish() {
            Tail::None => {}
            Tail::Words(t) => {
                on(if thinking {
                    Stream::Think(&t)
                } else {
                    Stream::Text(&t)
                });
            }
            Tail::Markup => {
                *whole = without_markup(whole);
                *broke = true;
            }
        }
    }
    Ok((turn, leaked))
}

fn run_raw(
    ep: &Endpoint,
    model: &str,
    system: &str,
    history: &[Msg],
    tools: &[ToolDef],
    opts: &Options,
    on: &mut dyn FnMut(Stream) -> bool,
) -> Result<Turn, String> {
    match (ep.kind.as_str(), ep.style.as_str()) {
        ("anthropic", _) | (_, "messages") => {
            anthropic(ep, model, system, history, tools, opts, on)
        }
        (_, "responses") => responses(ep, model, system, history, tools, opts, on),
        _ => {
            let here = (ep.base_url.clone(), model.to_string());
            if on_responses().lock().is_ok_and(|s| s.contains(&here)) {
                return responses(ep, model, system, history, tools, opts, on);
            }
            let first = chat_completions(ep, model, system, history, tools, opts, on);
            if !first.as_ref().is_err_and(|e| wants_responses(e)) {
                return first;
            }
            let again = responses(ep, model, system, history, tools, opts, on);
            match &again {
                // This server has no Responses API: Chat Completions takes tools without thinking.
                Err(e) if e.contains("answered 404") || e.contains("answered 405") => {
                    let mut plain = opts.clone();
                    plain.think = false;
                    plain.effort = Some(NO_EFFORT.into());
                    chat_completions(ep, model, system, history, tools, &plain, on).or(first)
                }
                _ => {
                    if again.is_ok() {
                        if let Ok(mut s) = on_responses().lock() {
                            s.insert(here);
                        }
                    }
                    again
                }
            }
        }
    }
}

/// The name an off (`none`) is remembered under when a model refuses it: its levels still work.
fn effort_key(model: &str, opts: &Options) -> String {
    if opts.effort.as_deref() == Some(NO_EFFORT) {
        format!("{model} {NO_EFFORT}")
    } else {
        model.to_string()
    }
}

/// One turn on Chat Completions, asked again without the thinking fields a model refuses.
fn chat_completions(
    ep: &Endpoint,
    model: &str,
    system: &str,
    history: &[Msg],
    tools: &[ToolDef],
    opts: &Options,
    on: &mut dyn FnMut(Stream) -> bool,
) -> Result<Turn, String> {
    // OpenAI-compatible servers (OpenRouter, LiteLLM routers…) send a model's raw
    // reasoning when asked; one that refuses the field is not asked again.
    let ask = opts.think && ep.kind == "custom" && thinks(model);
    let mut o = opts.clone();
    let key = effort_key(model, opts);
    let off = opts.effort.as_deref() == Some(NO_EFFORT);
    if !(opts.think || off) || !takes_effort(&key) {
        o.effort = None;
    }
    match chat(ep, model, system, history, tools, &o, ask, on) {
        Err(e) if wants_responses(&e) => Err(e),
        Err(e) if takes_cache(ep) && rejects_field(&e, "cache_control") => {
            refuse_cache(ep);
            chat(ep, model, system, history, tools, &o, ask, on)
        }
        // Any 400 while asking: once more without the fields; remember which when that
        // works (the effort first, when one was sent).
        Err(e) if (ask || o.effort.is_some()) && e.contains("answered 400") => {
            if o.effort.is_some() {
                let mut o2 = o.clone();
                o2.effort = None;
                let again = chat(ep, model, system, history, tools, &o2, ask, on);
                if again.is_ok() {
                    refuse_effort(&key);
                    return again;
                }
            }
            let mut o3 = o.clone();
            o3.effort = None;
            let again = chat(ep, model, system, history, tools, &o3, false, on);
            if again.is_ok() && ask {
                refuse_thinking(model);
            }
            again
        }
        other => other,
    }
}

/// OpenAI reasoning models (they can return reasoning summaries on the Responses API).
fn reasoning_model(model: &str) -> bool {
    let m = model
        .rsplit('/')
        .next()
        .unwrap_or(model)
        .to_ascii_lowercase();
    m.starts_with("o1")
        || m.starts_with("o3")
        || m.starts_with("o4")
        || gpt_version(m.split(':').next().unwrap_or(&m)).is_some_and(|v| v >= (5, 0))
}

/// The temperature to send: OpenAI's reasoning models refuse one while they think.
fn temperature(model: &str, opts: &Options) -> Option<f64> {
    let quiet = opts.effort.as_deref() == Some(NO_EFFORT);
    opts.temperature
        .filter(|_| quiet || !reasoning_model(model))
}

/// Read a server-sent event stream: `on_event(event name, data)` for each event; stops when
/// it returns false (the browser went away).
fn read_sse(
    resp: ureq::Response,
    mut on_event: impl FnMut(&str, &str) -> bool,
) -> Result<(), String> {
    let reader = BufReader::new(resp.into_reader());
    let mut event = String::new();
    let mut data = String::new();
    for line in reader.lines() {
        let line = line.map_err(|e| format!("the stream broke off: {e}"))?;
        if line.is_empty() {
            if !data.is_empty() {
                let keep = on_event(&event, &data);
                data.clear();
                event.clear();
                if !keep {
                    return Ok(());
                }
            }
            continue;
        }
        if let Some(v) = line.strip_prefix("event:") {
            event = v.trim().to_string();
        } else if let Some(v) = line.strip_prefix("data:") {
            if !data.is_empty() {
                data.push('\n');
            }
            data.push_str(v.trim_start());
        }
    }
    if !data.is_empty() {
        on_event(&event, &data);
    }
    Ok(())
}

fn args_value(raw: &str) -> Value {
    if raw.trim().is_empty() {
        json!({})
    } else {
        serde_json::from_str(raw).unwrap_or_else(|_| json!({"_raw": raw}))
    }
}

/// An image in a user turn: the staged upload's id, its media type and base64 bytes.
#[derive(Debug, Clone, PartialEq)]
pub struct Img {
    pub id: String,
    pub media: String,
    pub data: String,
}

impl Img {
    fn data_url(&self) -> String {
        format!("data:{};base64,{}", self.media, self.data)
    }
}

// ---------------- OpenAI Chat Completions (and custom providers) ----------------

fn chat_messages(system: &str, history: &[Msg]) -> Vec<Value> {
    let mut out = vec![json!({"role": "system", "content": system})];
    for m in history {
        match m {
            Msg::User(t) => out.push(json!({"role": "user", "content": t})),
            Msg::UserImages { text, images } => {
                let mut parts = vec![json!({"type": "text", "text": text})];
                parts.extend(
                    images
                        .iter()
                        .filter(|i| !i.data.is_empty())
                        .map(|i| json!({"type": "image_url", "image_url": {"url": i.data_url()}})),
                );
                out.push(json!({"role": "user", "content": parts}));
            }
            Msg::Assistant { text, calls, .. } => {
                let mut v = json!({"role": "assistant", "content": if text.is_empty() { Value::Null } else { json!(text) }});
                if !calls.is_empty() {
                    v["tool_calls"] = json!(calls
                        .iter()
                        .map(|c| json!({"id": c.id, "type": "function", "function": {"name": c.name, "arguments": c.arguments.to_string()}}))
                        .collect::<Vec<_>>());
                }
                out.push(v);
            }
            Msg::Tool {
                call_id, output, ..
            } => out.push(json!({"role": "tool", "tool_call_id": call_id, "content": output})),
        }
    }
    out
}

/// Splits streamed text into the answer and the model's raw thinking, which open models
/// (DeepSeek-R1, Qwen, Hermes…) write inline as `<think>…</think>` (also `<thinking>`,
/// `<reasoning>`). A tag cut between two chunks is held back until it is whole.
#[derive(Default)]
struct ThinkSplit {
    inside: bool,
    held: String,
}

const THINK_TAGS: &[&str] = &["think", "thinking", "reasoning"];

impl ThinkSplit {
    /// The chunk as `(is_thinking, text)` pieces, in order.
    fn feed(&mut self, chunk: &str) -> Vec<(bool, String)> {
        let mut buf = std::mem::take(&mut self.held);
        buf.push_str(chunk);
        let mut out: Vec<(bool, String)> = Vec::new();
        let mut push = |think: bool, t: &str| {
            if t.is_empty() {
                return;
            }
            match out.last_mut() {
                Some((k, s)) if *k == think => s.push_str(t),
                _ => out.push((think, t.to_string())),
            }
        };
        let mut rest: &str = &buf;
        loop {
            let want: Vec<String> = THINK_TAGS
                .iter()
                .map(|t| {
                    if self.inside {
                        format!("</{t}>")
                    } else {
                        format!("<{t}>")
                    }
                })
                .collect();
            let lower = rest.to_ascii_lowercase();
            let hit = want
                .iter()
                .filter_map(|w| lower.find(w.as_str()).map(|i| (i, w.len())))
                .min();
            match hit {
                Some((i, n)) => {
                    push(self.inside, &rest[..i]);
                    self.inside = !self.inside;
                    rest = &rest[i + n..];
                }
                None => {
                    // Hold back a tail that could be the start of a tag ("<thi").
                    let keep = rest
                        .rfind('<')
                        .filter(|&i| {
                            let tail = rest[i..].to_ascii_lowercase();
                            tail.len() < 13 && want.iter().any(|w| w.starts_with(tail.as_str()))
                        })
                        .unwrap_or(rest.len());
                    push(self.inside, &rest[..keep]);
                    self.held = rest[keep..].to_string();
                    break;
                }
            }
        }
        out
    }

    /// Whatever was held back at the end of the stream.
    fn finish(&mut self) -> Option<(bool, String)> {
        let t = std::mem::take(&mut self.held);
        (!t.is_empty()).then_some((self.inside, t))
    }
}

/// How open models (DeepSeek above all) mark a tool call in their raw output. The server should
/// turn it into a real call; when the model breaks the form, it comes through as text.
const CALL_MARKS: &[&str] = &[
    "<｜DSML｜",
    "</｜DSML｜",
    "<|DSML|",
    "</|DSML|",
    "<｜tool▁",
    "<｜/tool▁",
];

/// Holds streamed text back from the first tool mark on, until the end says whether it was a
/// call written as text or someone talking about such a mark.
#[derive(Default)]
struct MarkupCut {
    held: String,
    /// Inside backticks: a mark there is quoted.
    code: bool,
    marked: bool,
}

enum Tail {
    None,
    Words(String),
    Markup,
}

impl MarkupCut {
    /// What may be shown now.
    fn feed(&mut self, chunk: &str) -> String {
        self.held.push_str(chunk);
        if self.marked {
            return String::new();
        }
        let mut upto = self.held.len();
        for (i, c) in self.held.char_indices() {
            if c == '`' {
                self.code = !self.code;
            }
            if c != '<' || self.code {
                continue;
            }
            let rest = &self.held[i..];
            self.marked = CALL_MARKS.iter().any(|m| rest.starts_with(m));
            if self.marked || CALL_MARKS.iter().any(|m| m.starts_with(rest)) {
                upto = i;
                break;
            }
        }
        let held = self.held.split_off(upto);
        std::mem::replace(&mut self.held, held)
    }

    /// What was held back: a turn that ends in a mark broke off in a tool call.
    fn finish(&mut self) -> Tail {
        let t = std::mem::take(&mut self.held);
        let end = t.trim_end();
        let markup = self.marked
            && end.ends_with('>')
            && end
                .rfind('<')
                .is_some_and(|i| CALL_MARKS.iter().any(|m| end[i..].starts_with(m)));
        if t.is_empty() {
            Tail::None
        } else if markup {
            Tail::Markup
        } else {
            Tail::Words(t)
        }
    }
}

/// `text` up to its first tool mark.
fn without_markup(text: &str) -> String {
    let mut cut = MarkupCut::default();
    cut.feed(text).trim_end().to_string()
}

/// The part of what was sent that the provider read from its cache, under the name each server
/// gives it. `None` when it does not say.
fn from_cache(usage: &Value) -> Option<u64> {
    [
        // OpenAI and most who follow it, on Chat Completions and on Responses.
        &usage["prompt_tokens_details"]["cached_tokens"],
        &usage["input_tokens_details"]["cached_tokens"],
        // Kimi, and routers that flatten the details.
        &usage["cached_tokens"],
        // DeepSeek.
        &usage["prompt_cache_hit_tokens"],
        // Claude behind an OpenAI-style proxy.
        &usage["cache_read_input_tokens"],
        // Gemini and Ollama behind one.
        &usage["cachedContentTokenCount"],
        &usage["prompt_eval_cached_count"],
    ]
    .into_iter()
    // A server may fill in one of them and leave another at 0.
    .filter_map(Value::as_u64)
    .max()
}

/// Reasoning text in a streamed delta, in the field each server uses.
fn delta_reasoning(delta: &Value) -> String {
    // DeepSeek, vLLM, LM Studio: reasoning_content; OpenRouter, Groq, Ollama: reasoning;
    // some proxies: reasoning_text or thinking; OpenRouter also reasoning_details[].
    for k in [
        "reasoning_content",
        "reasoning",
        "reasoning_text",
        "thinking",
    ] {
        if let Some(t) = delta[k].as_str().filter(|t| !t.is_empty()) {
            return t.to_string();
        }
    }
    delta["reasoning_details"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|d| d["text"].as_str().or(d["summary"].as_str()))
                .collect::<String>()
        })
        .unwrap_or_default()
}

#[allow(clippy::too_many_arguments)]
fn chat(
    ep: &Endpoint,
    model: &str,
    system: &str,
    history: &[Msg],
    tools: &[ToolDef],
    opts: &Options,
    ask_reasoning: bool,
    on: &mut dyn FnMut(Stream) -> bool,
) -> Result<Turn, String> {
    let mut body = json!({
        "model": model,
        "messages": chat_messages(system, history),
        "stream": true,
        "stream_options": {"include_usage": true},
    });
    if !tools.is_empty() {
        body["tools"] = json!(tools
            .iter()
            .map(|t| json!({"type": "function", "function": {"name": t.name, "description": t.description, "parameters": t.parameters}}))
            .collect::<Vec<_>>());
    }
    if let Some(t) = temperature(model, opts) {
        body["temperature"] = json!(t);
    }
    if ask_reasoning {
        body["reasoning"] = match &opts.effort {
            Some(e) => json!({"effort": e}),
            None => json!({"enabled": true}),
        };
    } else if let Some(e) = &opts.effort {
        // OpenAI and OpenAI-style routers: the standard field (it stops at xhigh here).
        body["reasoning_effort"] = json!(if e == "max" { "xhigh" } else { e });
    }
    if ep.base_url.contains("openrouter.ai") && model.starts_with("anthropic/") && takes_cache(ep) {
        // The other makers cache there on their own; Claude has to be asked.
        body["cache_control"] = json!({"type": "ephemeral"});
    }
    if let Some(n) = opts.max_output {
        // OpenAI's newer models only take max_completion_tokens; compatible servers take max_tokens.
        body[if ep.kind == "openai" {
            "max_completion_tokens"
        } else {
            "max_tokens"
        }] = json!(n);
    }
    let resp = authed(ep, agent(ep).post(&url(ep, "chat/completions")))
        .set("Accept", "text/event-stream")
        .set("Content-Type", "application/json")
        .send_string(&body.to_string())
        .map_err(call_error)?;
    let mut turn = Turn::default();
    let mut parts: Vec<(String, String, String)> = Vec::new();
    let mut stopped = false;
    let mut split = ThinkSplit::default();
    read_sse(resp, |_, data| {
        if data == "[DONE]" {
            return false;
        }
        let Ok(v) = serde_json::from_str::<Value>(data) else {
            return true;
        };
        if let Some(u) = v.get("usage").filter(|u| u.is_object()) {
            // It may come in more than one chunk, and not every chunk has all of it.
            turn.input_tokens = u["prompt_tokens"].as_u64().or(turn.input_tokens);
            turn.output_tokens = u["completion_tokens"].as_u64().or(turn.output_tokens);
            turn.cached_tokens = from_cache(u).max(turn.cached_tokens);
            turn.thinking_tokens = u["completion_tokens_details"]["reasoning_tokens"]
                .as_u64()
                .or_else(|| u["reasoning_tokens"].as_u64())
                .or(turn.thinking_tokens);
        }
        let delta = &v["choices"][0]["delta"];
        let r = delta_reasoning(delta);
        if !r.is_empty() {
            turn.thinking.push_str(&r);
            if !on(Stream::Think(&r)) {
                stopped = true;
                return false;
            }
        }
        if let Some(t) = delta["content"].as_str() {
            for (think, piece) in split.feed(t) {
                let ok = if think {
                    turn.thinking.push_str(&piece);
                    on(Stream::Think(&piece))
                } else {
                    turn.text.push_str(&piece);
                    on(Stream::Text(&piece))
                };
                if !ok {
                    stopped = true;
                    return false;
                }
            }
        }
        if let Some(calls) = delta["tool_calls"].as_array() {
            for c in calls {
                let i = c["index"].as_u64().unwrap_or(parts.len() as u64) as usize;
                while parts.len() <= i {
                    parts.push(Default::default());
                }
                if let Some(id) = c["id"].as_str() {
                    parts[i].0 = id.to_string();
                }
                if let Some(n) = c["function"]["name"].as_str() {
                    parts[i].1.push_str(n);
                }
                if let Some(a) = c["function"]["arguments"].as_str() {
                    parts[i].2.push_str(a);
                }
            }
        }
        true
    })?;
    if stopped {
        return Err("stopped".into());
    }
    if let Some((think, t)) = split.finish() {
        if think {
            turn.thinking.push_str(&t);
            on(Stream::Think(&t));
        } else {
            turn.text.push_str(&t);
            on(Stream::Text(&t));
        }
    }
    // A model that thinks first may leave blank lines between its thinking and its answer.
    if !turn.thinking.is_empty() {
        let trimmed = turn.text.trim_start().to_string();
        turn.text = trimmed;
    }
    turn.calls = parts
        .into_iter()
        .enumerate()
        .filter(|(_, p)| !p.1.is_empty())
        .map(|(i, (id, name, args))| ToolCall {
            id: if id.is_empty() {
                format!("call_{i}")
            } else {
                id
            },
            name,
            arguments: args_value(&args),
            via: false,
        })
        .collect();
    Ok(turn)
}

// ---------------- OpenAI Responses ----------------

/// Whether a reply's own blocks come from the Responses API (Claude's have `thinking` instead).
fn has_reasoning(blocks: &[Value]) -> bool {
    blocks.iter().any(|b| b["type"] == "reasoning")
}

/// The history as input items. `replay` sends a reply's own items, its sealed reasoning
/// included, so the model picks its thinking up where it stopped to call a tool.
fn responses_input(history: &[Msg], replay: bool) -> Vec<Value> {
    let mut out = Vec::new();
    for m in history {
        match m {
            Msg::Assistant {
                raw: Some(Value::Array(items)),
                ..
            } if replay && has_reasoning(items) => out.extend(items.iter().cloned()),
            Msg::User(t) => out.push(json!({"role": "user", "content": t})),
            Msg::UserImages { text, images } => {
                let mut parts = vec![json!({"type": "input_text", "text": text})];
                parts.extend(
                    images
                        .iter()
                        .filter(|i| !i.data.is_empty())
                        .map(|i| json!({"type": "input_image", "image_url": i.data_url()})),
                );
                out.push(json!({"role": "user", "content": parts}));
            }
            Msg::Assistant { text, calls, .. } => {
                if !text.is_empty() {
                    out.push(json!({"role": "assistant", "content": text}));
                }
                for c in calls {
                    out.push(json!({"type": "function_call", "call_id": c.id, "name": c.name, "arguments": c.arguments.to_string()}));
                }
            }
            Msg::Tool {
                call_id, output, ..
            } => out.push(
                json!({"type": "function_call_output", "call_id": call_id, "output": output}),
            ),
        }
    }
    out
}

/// One turn on the Responses API, asked again without whatever thinking field the model or the
/// account refuses (a summary needs a verified organisation, a level may not exist).
fn responses(
    ep: &Endpoint,
    model: &str,
    system: &str,
    history: &[Msg],
    tools: &[ToolDef],
    opts: &Options,
    on: &mut dyn FnMut(Stream) -> bool,
) -> Result<Turn, String> {
    let named = reasoning_model(model);
    let key = effort_key(model, opts);
    let mut o = opts.clone();
    if !named || !takes_effort(&key) {
        o.effort = None;
    }
    let mut summary = opts.think && named && thinks(model);
    let mut replay = history.iter().any(
        |m| matches!(m, Msg::Assistant { raw: Some(Value::Array(a)), .. } if has_reasoning(a)),
    );
    let (mut no_level, mut no_summary) = (false, false);
    loop {
        let res = responses_once(ep, model, system, history, tools, &o, summary, replay, on);
        let e = match &res {
            Ok(_) => {
                if no_level {
                    refuse_effort(&key);
                }
                if no_summary {
                    refuse_thinking(model);
                }
                return res;
            }
            Err(e) if e.contains("answered 400") => e.to_ascii_lowercase(),
            Err(_) => return res,
        };
        let about = ["reasoning", "effort", "unsupported value"]
            .iter()
            .any(|w| e.contains(w));
        if replay && (e.contains("encrypted") || e.contains("reasoning item")) {
            replay = false;
        } else if summary && e.contains("summar") {
            (summary, no_summary) = (false, true);
        } else if about && o.effort.is_some() {
            (o.effort, no_level) = (None, true);
        } else if about && summary {
            (summary, no_summary) = (false, true);
        } else {
            return res;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn responses_once(
    ep: &Endpoint,
    model: &str,
    system: &str,
    history: &[Msg],
    tools: &[ToolDef],
    opts: &Options,
    summary: bool,
    replay: bool,
    on: &mut dyn FnMut(Stream) -> bool,
) -> Result<Turn, String> {
    let mut body = json!({
        "model": model,
        "instructions": system,
        "input": responses_input(history, replay),
        "stream": true,
        "store": false,
    });
    if !tools.is_empty() {
        body["tools"] = json!(tools
            .iter()
            .map(|t| json!({"type": "function", "name": t.name, "description": t.description, "parameters": t.parameters}))
            .collect::<Vec<_>>());
    }
    if let Some(t) = temperature(model, opts) {
        body["temperature"] = json!(t);
    }
    if let Some(n) = opts.max_output {
        body["max_output_tokens"] = json!(n);
    }
    if summary {
        body["reasoning"]["summary"] = json!("auto");
    }
    if let Some(e) = &opts.effort {
        body["reasoning"]["effort"] = json!(e);
    }
    let resp = authed(ep, agent(ep).post(&url(ep, "responses")))
        .set("Accept", "text/event-stream")
        .set("Content-Type", "application/json")
        .send_string(&body.to_string())
        .map_err(call_error)?;
    let mut turn = Turn::default();
    let mut items: Vec<Value> = Vec::new();
    let mut stopped = false;
    let mut failure: Option<String> = None;
    read_sse(resp, |event, data| {
        let Ok(v) = serde_json::from_str::<Value>(data) else {
            return true;
        };
        let kind = v["type"].as_str().unwrap_or(event);
        if kind == "response.output_item.done" {
            items.push(sent_back(&v["item"]));
        }
        match kind {
            "response.output_text.delta" => {
                if let Some(t) = v["delta"].as_str() {
                    turn.text.push_str(t);
                    if !on(Stream::Text(t)) {
                        stopped = true;
                        return false;
                    }
                }
            }
            "response.reasoning_summary_text.delta" => {
                if let Some(t) = v["delta"].as_str() {
                    turn.thinking.push_str(t);
                    if !on(Stream::Think(t)) {
                        stopped = true;
                        return false;
                    }
                }
            }
            "response.reasoning_summary_part.done" => turn.thinking.push_str("\n\n"),
            "response.output_item.done" if v["item"]["type"] == "function_call" => {
                let it = &v["item"];
                turn.calls.push(ToolCall {
                    id: it["call_id"].as_str().unwrap_or("call").to_string(),
                    name: it["name"].as_str().unwrap_or("").to_string(),
                    arguments: args_value(it["arguments"].as_str().unwrap_or("")),
                    via: false,
                });
            }
            "response.completed" | "response.incomplete" => {
                let u = &v["response"]["usage"];
                turn.input_tokens = u["input_tokens"].as_u64();
                turn.output_tokens = u["output_tokens"].as_u64();
                turn.cached_tokens = from_cache(u);
                turn.thinking_tokens = u["output_tokens_details"]["reasoning_tokens"].as_u64();
                return false;
            }
            "response.failed" | "error" => {
                failure = Some(
                    v["response"]["error"]["message"]
                        .as_str()
                        .or_else(|| v["message"].as_str())
                        .unwrap_or("the provider stopped the reply")
                        .to_string(),
                );
                return false;
            }
            _ => {}
        }
        true
    })?;
    if stopped {
        return Err("stopped".into());
    }
    if let Some(f) = failure {
        return Err(f);
    }
    // Kept only when the reply carried reasoning that can be sent back.
    let sealed = |i: &Value| {
        i["encrypted_content"]
            .as_str()
            .is_some_and(|c| !c.is_empty())
    };
    items.retain(|i| i["type"] != "reasoning" || sealed(i));
    if has_reasoning(&items) {
        turn.raw = Some(Value::Array(items));
    }
    Ok(turn)
}

/// An output item as the next request takes it: nothing is stored on the server, so ids that
/// point there go.
fn sent_back(item: &Value) -> Value {
    let mut item = item.clone();
    if let Some(o) = item.as_object_mut() {
        o.remove("id");
        o.remove("status");
    }
    item
}

// ---------------- Anthropic Messages ----------------

fn anthropic_messages(history: &[Msg], replay: bool) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    let mut push = |role: &str, block: Value| {
        if let Some(last) = out.last_mut() {
            if last["role"] == role {
                if let Some(arr) = last["content"].as_array_mut() {
                    arr.push(block);
                    return;
                }
            }
        }
        out.push(json!({"role": role, "content": [block]}));
    };
    for m in history {
        match m {
            Msg::User(t) => push("user", json!({"type": "text", "text": t})),
            Msg::UserImages { text, images } => {
                for i in images.iter().filter(|i| !i.data.is_empty()) {
                    push(
                        "user",
                        json!({"type": "image", "source": {"type": "base64", "media_type": i.media, "data": i.data}}),
                    );
                }
                push("user", json!({"type": "text", "text": text}));
            }
            Msg::Assistant {
                raw: Some(Value::Array(blocks)),
                ..
            } if replay && !blocks.is_empty() && !has_reasoning(blocks) => {
                // The reply exactly as the model gave it, thinking blocks included.
                for b in blocks {
                    push("assistant", b.clone());
                }
            }
            Msg::Assistant { text, calls, .. } => {
                if !text.is_empty() {
                    push("assistant", json!({"type": "text", "text": text}));
                }
                for c in calls {
                    push(
                        "assistant",
                        json!({"type": "tool_use", "id": c.id, "name": c.name, "input": c.arguments}),
                    );
                }
            }
            Msg::Tool {
                call_id, output, ..
            } => push(
                "user",
                json!({"type": "tool_result", "tool_use_id": call_id, "content": output}),
            ),
        }
    }
    out
}

/// Anthropic Messages: adaptive thinking with summaries where the model takes it, earlier
/// replies replayed verbatim. If the API refuses a replayed thinking block (the history
/// changed), it is asked once more with every thinking block left out, as Anthropic advises.
fn anthropic(
    ep: &Endpoint,
    model: &str,
    system: &str,
    history: &[Msg],
    tools: &[ToolDef],
    opts: &Options,
    on: &mut dyn FnMut(Stream) -> bool,
) -> Result<Turn, String> {
    let mut think = opts.think && thinks(model);
    let mut replay = true;
    let mut opts = opts.clone();
    if !takes_effort(model) {
        opts.effort = None;
    }
    for _ in 0..4 {
        match anthropic_once(ep, model, system, history, tools, &opts, think, replay, on) {
            Err(e) if replay && e.contains("answered 400") && e.contains("signature") => {
                replay = false
            }
            Err(e)
                if opts.effort.is_some()
                    && (rejects_field(&e, "effort") || rejects_field(&e, "output_config")) =>
            {
                refuse_effort(model);
                opts.effort = None;
            }
            Err(e) if think && rejects_field(&e, "thinking") => {
                refuse_thinking(model);
                think = false;
            }
            Err(e) if rejects_field(&e, "cache_control") => refuse_cache(ep),
            other => return other,
        }
    }
    anthropic_once(ep, model, system, history, tools, &opts, false, false, on)
}

#[allow(clippy::too_many_arguments)]
fn anthropic_once(
    ep: &Endpoint,
    model: &str,
    system: &str,
    history: &[Msg],
    tools: &[ToolDef],
    opts: &Options,
    think: bool,
    replay: bool,
    on: &mut dyn FnMut(Stream) -> bool,
) -> Result<Turn, String> {
    let mut body = json!({
        "model": model,
        "system": system,
        "messages": anthropic_messages(history, replay),
        "max_tokens": opts.max_output.unwrap_or(16_000),
        "stream": true,
    });
    if ep.kind == "anthropic" && takes_cache(ep) {
        // The tools, the instructions and the chat so far are read from Anthropic's cache at
        // the next step or message, at a fraction of the price.
        body["cache_control"] = json!({"type": "ephemeral"});
    }
    if !tools.is_empty() {
        body["tools"] = json!(tools
            .iter()
            .map(|t| json!({"name": t.name, "description": t.description, "input_schema": t.parameters}))
            .collect::<Vec<_>>());
    }
    if think {
        body["thinking"] = json!({"type": "adaptive", "display": "summarized"});
        if let Some(e) = &opts.effort {
            body["output_config"] = json!({"effort": e});
        }
    } else if let Some(t) = opts.temperature {
        body["temperature"] = json!(t.min(1.0));
    }
    let resp = authed(ep, agent(ep).post(&url(ep, "messages")))
        .set("Accept", "text/event-stream")
        .set("Content-Type", "application/json")
        .send_string(&body.to_string())
        .map_err(call_error)?;
    let mut turn = Turn::default();
    // The reply's content blocks by index, and each tool_use block's partial JSON.
    let mut blocks: Vec<Value> = Vec::new();
    let mut partial: Vec<String> = Vec::new();
    let mut stopped = false;
    let mut failure: Option<String> = None;
    read_sse(resp, |event, data| {
        let Ok(v) = serde_json::from_str::<Value>(data) else {
            return true;
        };
        let kind = v["type"].as_str().unwrap_or(event);
        match kind {
            "message_start" => {
                // Anthropic counts what it read from or wrote to its cache apart.
                let u = &v["message"]["usage"];
                turn.cached_tokens = u["cache_read_input_tokens"].as_u64();
                turn.input_tokens = u["input_tokens"].as_u64().map(|n| {
                    n + turn.cached_tokens.unwrap_or(0)
                        + u["cache_creation_input_tokens"].as_u64().unwrap_or(0)
                });
            }
            "content_block_start" => {
                let i = v["index"].as_u64().unwrap_or(0) as usize;
                while blocks.len() <= i {
                    blocks.push(Value::Null);
                    partial.push(String::new());
                }
                blocks[i] = v["content_block"].clone();
            }
            "content_block_delta" => {
                let i = v["index"].as_u64().unwrap_or(0) as usize;
                let d = &v["delta"];
                let Some(b) = blocks.get_mut(i) else {
                    return true;
                };
                match d["type"].as_str().unwrap_or("") {
                    "text_delta" => {
                        let t = d["text"].as_str().unwrap_or("");
                        b["text"] = json!(format!("{}{t}", b["text"].as_str().unwrap_or("")));
                        turn.text.push_str(t);
                        if !on(Stream::Text(t)) {
                            stopped = true;
                            return false;
                        }
                    }
                    "thinking_delta" => {
                        let t = d["thinking"].as_str().unwrap_or("");
                        b["thinking"] =
                            json!(format!("{}{t}", b["thinking"].as_str().unwrap_or("")));
                        turn.thinking.push_str(t);
                        if !t.is_empty() && !on(Stream::Think(t)) {
                            stopped = true;
                            return false;
                        }
                    }
                    "signature_delta" => {
                        let sig = d["signature"].as_str().unwrap_or("");
                        b["signature"] =
                            json!(format!("{}{sig}", b["signature"].as_str().unwrap_or("")));
                    }
                    "input_json_delta" => {
                        partial[i].push_str(d["partial_json"].as_str().unwrap_or(""))
                    }
                    _ => {}
                }
            }
            "content_block_stop" => {
                let i = v["index"].as_u64().unwrap_or(0) as usize;
                if blocks.get(i).is_some_and(|b| b["type"] == "thinking")
                    && !turn.thinking.is_empty()
                    && !turn.thinking.ends_with("\n\n")
                {
                    turn.thinking.push_str("\n\n");
                }
            }
            "message_delta" => {
                let u = &v["usage"];
                turn.output_tokens = u["output_tokens"].as_u64().or(turn.output_tokens);
                // Some servers only know what came from the cache once the reply is written.
                if let Some(n) = u["cache_read_input_tokens"]
                    .as_u64()
                    .filter(|n| *n > turn.cached_tokens.unwrap_or(0))
                {
                    turn.cached_tokens = Some(n);
                    turn.input_tokens = u["input_tokens"]
                        .as_u64()
                        .map(|i| i + n + u["cache_creation_input_tokens"].as_u64().unwrap_or(0))
                        .max(turn.input_tokens);
                }
            }
            "message_stop" => return false,
            "error" => {
                failure = Some(
                    v["error"]["message"]
                        .as_str()
                        .unwrap_or("the provider stopped the reply")
                        .to_string(),
                );
                return false;
            }
            _ => {}
        }
        true
    })?;
    if stopped {
        return Err("stopped".into());
    }
    if let Some(f) = failure {
        return Err(f);
    }
    for (i, b) in blocks.iter_mut().enumerate() {
        if b["type"] == "tool_use" {
            b["input"] = args_value(&partial[i]);
            turn.calls.push(ToolCall {
                id: b["id"].as_str().unwrap_or("").to_string(),
                name: b["name"].as_str().unwrap_or("").to_string(),
                arguments: b["input"].clone(),
                via: false,
            });
        }
    }
    blocks.retain(|b| !b.is_null());
    // Kept only when the reply carried thinking: then it must go back exactly as it came.
    if blocks
        .iter()
        .any(|b| matches!(b["type"].as_str(), Some("thinking" | "redacted_thinking")))
    {
        turn.raw = Some(Value::Array(blocks));
    }
    Ok(turn)
}

#[cfg(test)]
mod tests {

    #[test]
    fn what_came_from_the_cache_is_read_under_every_name() {
        for (usage, want) in [
            (
                json!({"prompt_tokens": 9, "prompt_tokens_details": {"cached_tokens": 7}}),
                Some(7),
            ),
            (
                json!({"input_tokens": 9, "input_tokens_details": {"cached_tokens": 6}}),
                Some(6),
            ),
            (json!({"prompt_tokens": 9, "cached_tokens": 5}), Some(5)),
            (
                json!({"prompt_tokens": 9, "prompt_cache_hit_tokens": 4}),
                Some(4),
            ),
            (
                json!({"prompt_tokens": 9, "cache_read_input_tokens": 3}),
                Some(3),
            ),
            (
                json!({"prompt_tokens": 9, "cached_tokens": 5, "prompt_tokens_details": {"cached_tokens": 0}}),
                Some(5),
            ),
            (json!({"prompt_tokens": 9, "cached_tokens": 0}), Some(0)),
            (
                json!({"prompt_tokens": 9, "prompt_tokens_details": null}),
                None,
            ),
        ] {
            assert_eq!(from_cache(&usage), want, "{usage}");
        }
    }

    #[test]
    fn think_levels_follow_the_model() {
        assert_eq!(
            think_levels("anthropic", "messages", "claude-sonnet-4-5"),
            None
        );
        assert_eq!(think_levels("custom", "", "llama3"), None);
        assert_eq!(
            think_levels("openai", "", "o3-mini"),
            Some(&["auto", "low", "medium", "high"][..])
        );
        assert_eq!(
            think_levels("custom", "", "deepseek/deepseek-r1"),
            Some(&["auto"][..])
        );
        assert_eq!(
            think_levels("custom", "", "x-ai/grok-3-mini"),
            Some(&["auto", "low", "high"][..])
        );
        assert_eq!(fit_level("openai", "", "o3", "off"), "auto");
        assert_eq!(fit_level("custom", "", "grok-3-mini", "medium"), "high");
        assert_eq!(fit_level("custom", "", "llama3", "off"), "off");
    }

    /// Each row is a model's page in OpenAI's docs.
    #[test]
    fn openai_models_offer_the_levels_on_their_pages() {
        let has = |m: &str, l: &str| think_levels("openai", "", m).unwrap().contains(&l);
        for m in [
            "gpt-5.1",
            "gpt-5.5",
            "gpt-5.6-luna",
            "gpt-6-luna",
            "gpt-6-sol",
            "openai/gpt-6.1-terra",
        ] {
            assert!(has(m, "off"), "{m} can stop thinking");
        }
        for m in [
            "o3",
            "gpt-5",
            "gpt-5-mini",
            "gpt-5.4-pro",
            "gpt-6-astra",
            "gpt-6.1-sol",
            "gpt-6.3-astra",
            "gpt-7",
        ] {
            assert!(!has(m, "off"), "{m} always thinks");
        }
        assert!(has("gpt-5.2", "xhigh") && !has("gpt-5.1", "xhigh"));
        assert!(has("gpt-5.6", "max") && !has("gpt-5.5-2026-04-23", "max"));
        assert!(!has("gpt-5.4-pro", "low"));
        assert!(!reasoning_model("gpt-4.1") && !reasoning_model("gpt-4o"));
        assert_eq!(think_levels("openai", "", "gpt-4.1"), None);
    }

    #[test]
    fn a_level_becomes_the_effort_a_model_takes() {
        let effort = |m: &str, l: &str| {
            let mut o = Options::default();
            o.set_level(&ep("http://x", "responses"), m, l);
            (o.think, o.effort)
        };
        assert_eq!(effort("gpt-6-luna", "off"), (false, Some("none".into())));
        assert_eq!(effort("gpt-6-astra", "off"), (true, None));
        assert_eq!(effort("gpt-6-luna", "max"), (true, Some("max".into())));
        assert_eq!(effort("gpt-5.1", "max"), (true, Some("high".into())));
        assert_eq!(effort("llama3", "xhigh"), (true, Some("high".into())));
        assert_eq!(effort("llama3", "off"), (false, None));
    }

    fn ep(base: &str, style: &str) -> Endpoint {
        Endpoint {
            kind: "openai".into(),
            style: style.into(),
            base_url: base.into(),
            api_key: "k".into(),
            ca: String::new(),
            ca_bound: false,
        }
    }

    /// A server that answers each request with the next reply, and what it was asked.
    fn server(
        replies: Vec<(u16, String)>,
    ) -> (String, std::thread::JoinHandle<Vec<(String, Value)>>) {
        use std::io::{BufReader, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/v1", l.local_addr().unwrap());
        let seen = std::thread::spawn(move || {
            let mut asked = Vec::new();
            for (code, body) in replies {
                let mut c = next_call(&l);
                let mut r = BufReader::new(c.try_clone().unwrap());
                let (mut path, mut len) = (String::new(), 0);
                loop {
                    let mut line = String::new();
                    r.read_line(&mut line).unwrap();
                    if path.is_empty() {
                        path = line.split(' ').nth(1).unwrap_or("").to_string();
                    }
                    if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        len = n.trim().parse().unwrap();
                    }
                    if line.trim().is_empty() {
                        break;
                    }
                }
                let mut buf = vec![0; len];
                r.read_exact(&mut buf).unwrap();
                asked.push((path, serde_json::from_slice(&buf).unwrap_or(Value::Null)));
                write!(
                    c,
                    "HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
            asked
        });
        (base, seen)
    }

    /// The next request; one that never comes fails the test instead of holding it up.
    fn next_call(l: &std::net::TcpListener) -> std::net::TcpStream {
        l.set_nonblocking(true).unwrap();
        let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            match l.accept() {
                Ok((c, _)) => {
                    c.set_nonblocking(false).unwrap();
                    return c;
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    assert!(std::time::Instant::now() < until, "nobody asked");
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                Err(e) => panic!("{e}"),
            }
        }
    }

    fn refusal(msg: &str) -> (u16, String) {
        (400, json!({"error": {"message": msg}}).to_string())
    }

    fn sse(events: &[Value]) -> (u16, String) {
        let body = events.iter().map(|e| format!("data: {e}\n\n")).collect();
        (200, body)
    }

    fn answer(text: &str) -> (u16, String) {
        sse(&[
            json!({"type": "response.output_text.delta", "delta": text}),
            json!({"type": "response.completed", "response": {"usage": {}}}),
        ])
    }

    const CONFLICT: &str = "On this model, function tools conflict with the default 'reasoning_effort' in Chat Completions. For reasoning across tool turns, check whether /v1/responses supports your model and settings.";

    fn tool() -> Vec<ToolDef> {
        vec![ToolDef {
            name: "search_memory".into(),
            description: "Search".into(),
            parameters: json!({"type": "object"}),
        }]
    }

    /// Codrihub/memora#66: tools and thinking together, on Chat Completions.
    #[test]
    fn a_model_that_needs_the_responses_api_is_moved_there() {
        let (base, seen) = server(vec![refusal(CONFLICT), answer("hi"), answer("again")]);
        let e = ep(&base, "chat");
        let mut o = Options {
            temperature: Some(0.4),
            ..Default::default()
        };
        o.set_level(&e, "gpt-6-luna", "low");
        let ask = |o: &Options| {
            run(&e, "gpt-6-luna", "", &history(), &tool(), o, &mut |_| true).map(|t| t.text)
        };
        assert_eq!(ask(&o).as_deref(), Ok("hi"));
        assert_eq!(ask(&o).as_deref(), Ok("again"));
        let seen = seen.join().unwrap();
        let paths: Vec<&str> = seen.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(
            paths,
            ["/v1/chat/completions", "/v1/responses", "/v1/responses"],
            "the second turn goes straight there"
        );
        assert_eq!(seen[1].1["reasoning"]["effort"], "low");
        assert!(
            seen[1].1.get("temperature").is_none(),
            "refused while thinking"
        );
    }

    #[test]
    fn a_server_without_the_responses_api_gets_tools_without_thinking() {
        let done = sse(&[json!({"choices": [{"delta": {"content": "ok"}}]})]);
        let (base, seen) = server(vec![refusal(CONFLICT), (404, "{}".into()), done]);
        let e = ep(&base, "chat");
        let got = run(
            &e,
            "gpt-6-luna",
            "",
            &history(),
            &tool(),
            &Options::default(),
            &mut |_| true,
        );
        assert_eq!(got.unwrap().text, "ok");
        assert_eq!(seen.join().unwrap()[2].1["reasoning_effort"], "none");
    }

    /// An unverified organisation gets no summaries; the level it picked still counts.
    #[test]
    fn a_refused_summary_keeps_the_level() {
        let no = "Your organization must be verified to generate reasoning summaries.";
        let (base, seen) = server(vec![refusal(no), answer("ok")]);
        let e = ep(&base, "responses");
        let mut o = Options::default();
        o.set_level(&e, "gpt-6-luna-unverified", "high");
        let got = run(
            &e,
            "gpt-6-luna-unverified",
            "",
            &history(),
            &[],
            &o,
            &mut |_| true,
        );
        assert_eq!(got.unwrap().text, "ok");
        let seen = seen.join().unwrap();
        assert_eq!(
            seen[0].1["reasoning"],
            json!({"summary": "auto", "effort": "high"})
        );
        assert_eq!(seen[1].1["reasoning"], json!({"effort": "high"}));
    }

    #[test]
    fn sealed_reasoning_goes_back_with_the_tool_result() {
        let item = |v: Value| json!({"type": "response.output_item.done", "item": v});
        let (base, seen) = server(vec![
            sse(&[
                item(
                    json!({"type": "reasoning", "id": "rs_1", "summary": [], "encrypted_content": "abc"}),
                ),
                item(
                    json!({"type": "function_call", "id": "fc_1", "status": "completed", "call_id": "c1", "name": "search_memory", "arguments": "{}"}),
                ),
                json!({"type": "response.completed", "response": {"usage": {}}}),
            ]),
            refusal("The encrypted content could not be verified."),
            answer("done"),
        ]);
        let e = ep(&base, "responses");
        let o = Options::default();
        let mut h = vec![Msg::User("find it".into())];
        let t = run(&e, "gpt-6-sol", "", &h, &tool(), &o, &mut |_| true).unwrap();
        h.push(Msg::Assistant {
            text: t.text,
            calls: t.calls,
            raw: t.raw,
        });
        h.push(Msg::Tool {
            call_id: "c1".into(),
            name: "search_memory".into(),
            output: "[]".into(),
        });
        let t = run(&e, "gpt-6-sol", "", &h, &tool(), &o, &mut |_| true).unwrap();
        assert_eq!(t.text, "done");
        let seen = seen.join().unwrap();
        assert_eq!(
            seen[1].1["input"][1],
            json!({"type": "reasoning", "summary": [], "encrypted_content": "abc"})
        );
        // Refused (another account's key, say): once more as plain messages.
        assert_eq!(seen[2].1["input"][1]["type"], "function_call");
        // Claude is never sent another maker's blocks.
        assert_eq!(
            anthropic_messages(&h, true)[1]["content"][0]["type"],
            "tool_use"
        );
    }

    #[test]
    fn an_answer_now_asks_for_as_little_thinking_as_the_model_can_do() {
        let least = |kind: &str, model: &str, thinker: bool| {
            let ep = Endpoint {
                kind: kind.into(),
                style: String::new(),
                base_url: "https://ai.example.com/v1".into(),
                api_key: String::new(),
                ca: String::new(),
                ca_bound: false,
            };
            let mut o = Options {
                think: true,
                effort: Some("high".into()),
                ..Default::default()
            };
            o.set_least(&ep, model, thinker);
            (o.think, o.effort)
        };
        // It can be told not to think; it cannot, so low; it takes no level at all.
        assert_eq!(
            least("openai", "gpt-5.2", true),
            (false, Some("none".into()))
        );
        assert_eq!(
            least("custom", "gpt-oss-120b", true),
            (true, Some("low".into()))
        );
        assert_eq!(least("custom", "deepseek-r1", true), (true, None));
        assert!(!least("anthropic", "claude-opus-5-5", true).0);
        // Unknown by name: low once it was seen thinking, else nothing is asked for.
        assert_eq!(
            least("custom", "house-blend", true),
            (true, Some("low".into()))
        );
        assert_eq!(least("custom", "house-blend", false), (false, None));
    }

    #[test]
    fn router_aliases_get_a_thinking_level_until_refused() {
        assert!(may_think("openai", "chat", "hai-test-alias"));
        assert!(!may_think("anthropic", "messages", "claude-3-5-sonnet"));
        assert!(may_think("anthropic", "messages", "claude-opus-5-5"));
        refuse_effort("hai-refuser");
        assert!(may_think("openai", "chat", "hai-refuser"));
        refuse_thinking("hai-refuser");
        assert!(!may_think("openai", "chat", "hai-refuser"));
    }

    #[test]
    fn model_lists_give_limits_in_every_common_shape() {
        let anthropic = listed(&json!({"id": "claude-opus-5-5", "display_name": "Claude Opus 5.5", "max_input_tokens": 1000000, "max_tokens": 128000})).unwrap();
        assert_eq!(
            (
                anthropic.label.as_str(),
                anthropic.context_window,
                anthropic.max_output
            ),
            ("Claude Opus 5.5", Some(1_000_000), Some(128_000))
        );
        let openrouter = listed(&json!({"id": "x/y", "name": "x/y", "context_length": 65536, "top_provider": {"max_completion_tokens": 8192}})).unwrap();
        assert_eq!(
            (
                openrouter.label.as_str(),
                openrouter.context_window,
                openrouter.max_output
            ),
            ("", Some(65536), Some(8192))
        );
        let groq =
            listed(&json!({"id": "g", "context_window": 131072, "max_completion_tokens": 32768}))
                .unwrap();
        assert_eq!(
            (groq.context_window, groq.max_output),
            (Some(131_072), Some(32_768))
        );
        let vllm = listed(&json!({"id": "v", "max_model_len": 32768})).unwrap();
        assert_eq!((vllm.context_window, vllm.max_output), (Some(32_768), None));
        let openai = listed(&json!({"id": "gpt-x", "object": "model"})).unwrap();
        assert_eq!((openai.context_window, openai.max_output), (None, None));
        assert!(listed(&json!({"object": "model"})).is_none());
    }

    use super::*;

    #[test]
    fn an_html_error_page_reads_as_its_title() {
        let raw = "[x/deepseek] [502]: <!DOCTYPE html> <html lang=\"en\"> <head> <title>proxy.example | 502: Bad gateway</title> </head> <body> Ray 4011 </body> </html> (reset after 30s)";
        assert_eq!(
            condense_error(raw),
            "[x/deepseek] [502]: proxy.example | 502: Bad gateway (reset after 30s)"
        );
        assert_eq!(
            condense_error("plain  message\n here"),
            "plain message here"
        );
        assert!(condense_error(&"a".repeat(900)).chars().count() <= 401);
    }

    /// What a cut made of `text`, fed in pieces of `n` characters: shown at once, and the tail.
    fn cut(text: &str, n: usize) -> (String, Tail) {
        let (mut c, chars) = (MarkupCut::default(), text.chars().collect::<Vec<_>>());
        let shown = chars
            .chunks(n)
            .map(|p| c.feed(&p.iter().collect::<String>()))
            .collect();
        (shown, c.finish())
    }

    #[test]
    fn a_tool_call_written_as_text_is_cut_and_a_quoted_one_stays() {
        let end = "\n</｜DSML｜ parameter>\n</｜DSML｜ invoke>\n</｜DSML｜ calls>";
        for n in [1, 3, 500] {
            let (shown, tail) = cut(&format!("Let me look.{end}"), n);
            assert_eq!(shown, "Let me look.\n");
            assert!(matches!(tail, Tail::Markup));
            // Someone writing about it: in backticks at once, bare once the text is whole.
            let quoted = "The tag `</｜DSML｜ calls>` closes a call, a < b and so on";
            let (shown, tail) = cut(quoted, n);
            assert_eq!(shown, quoted);
            assert!(matches!(tail, Tail::None));
            let (shown, tail) = cut("You saw </｜DSML｜ calls> in the chat.", n);
            assert_eq!(shown, "You saw ");
            assert!(matches!(tail, Tail::Words(t) if t == "</｜DSML｜ calls> in the chat."));
        }
        assert_eq!(without_markup(&format!("Hi{end}")), "Hi");
        assert!(matches!(cut("a <", 1).1, Tail::Words(t) if t == "<"));
    }

    #[test]
    fn a_broken_answer_is_asked_for_again() {
        let thought = |t: &str| {
            sse(&[
                json!({"choices": [{"delta": {"reasoning_content": t}}], "usage": {"prompt_tokens": 100, "completion_tokens": 5}}),
            ])
        };
        let broken =
            || thought("Reduced\">\n</｜DSML｜ parameter>\n</｜DSML｜ invoke>\n</｜DSML｜ calls>");
        let good = sse(&[json!({"choices": [{"delta": {"content": "Here it is."}}]})]);
        let step = |replies: Vec<(u16, String)>, history: &[Msg]| {
            let (base, seen) = server(replies);
            let mut shown = String::new();
            let got = run_step(
                &ep(&base, "chat"),
                "m",
                "",
                history,
                &tool(),
                &Options::default(),
                &mut |p| {
                    match p {
                        Stream::Text(t) | Stream::Think(t) => shown.push_str(t),
                        Stream::Again => shown.push('|'),
                    }
                    true
                },
            )
            .unwrap();
            assert!(!shown.contains("DSML"), "{shown}");
            (got, shown, seen.join().unwrap().len())
        };
        let (turn, shown, asked) = step(vec![broken(), good.clone()], &history());
        assert_eq!((turn.text.as_str(), asked), ("Here it is.", 2));
        assert!(shown.ends_with("|Here it is."));
        assert_eq!(turn.spoiled[0].input_tokens, Some(100), "it still counts");
        // Broken every time, before a word was said: told so, not an answer without a word.
        let unsaid = [Msg::User("find my plan".into())];
        let (turn, _, asked) = step(vec![broken(), thought("Hm"), broken()], &unsaid);
        assert_eq!((turn.broken, turn.spoiled.len(), asked), (true, 3, 3));
        // Nothing to add once it has spoken: that is an end, not a fault.
        let mut spoke = history();
        spoke.push(Msg::Assistant {
            text: "Done.".into(),
            calls: Vec::new(),
            raw: None,
        });
        let (turn, _, asked) = step(vec![thought("Nothing more")], &spoke);
        assert_eq!((turn.broken, asked), (false, 1));
    }

    #[test]
    fn inline_think_tags_become_thinking_even_split_across_chunks() {
        let mut sp = ThinkSplit::default();
        let mut think = String::new();
        let mut text = String::new();
        for chunk in [
            "<thi",
            "nk>The user wants ",
            "a plan.</th",
            "ink>\n\nHere is ",
            "the plan.",
            " a < b",
        ] {
            for (k, t) in sp.feed(chunk) {
                if k {
                    think.push_str(&t)
                } else {
                    text.push_str(&t)
                }
            }
        }
        if let Some((k, t)) = sp.finish() {
            if k {
                think.push_str(&t)
            } else {
                text.push_str(&t)
            }
        }
        assert_eq!(think, "The user wants a plan.");
        assert_eq!(text, "\n\nHere is the plan. a < b");
        let mut sp2 = ThinkSplit::default();
        let got = sp2.feed("<Thinking>hmm</Thinking>ok");
        assert_eq!(
            got,
            vec![(true, "hmm".to_string()), (false, "ok".to_string())]
        );
    }

    #[test]
    fn reasoning_is_read_from_every_common_field() {
        assert_eq!(delta_reasoning(&json!({"reasoning_content": "a"})), "a");
        assert_eq!(delta_reasoning(&json!({"reasoning": "b"})), "b");
        assert_eq!(
            delta_reasoning(
                &json!({"reasoning_details": [{"type": "reasoning.text", "text": "c"}]})
            ),
            "c"
        );
        assert_eq!(delta_reasoning(&json!({"content": "x"})), "");
    }

    #[test]
    fn pictures_go_to_each_api_in_its_own_shape() {
        let img = Img {
            id: "u1".into(),
            media: "image/png".into(),
            data: "QUJD".into(),
        };
        let gone = Img {
            id: "u2".into(),
            media: String::new(),
            data: String::new(),
        };
        let h = vec![Msg::UserImages {
            text: "what is this?".into(),
            images: vec![img, gone],
        }];
        let c = chat_messages("sys", &h);
        assert_eq!(c[1]["content"][0]["text"], "what is this?");
        assert_eq!(
            c[1]["content"][1]["image_url"]["url"],
            "data:image/png;base64,QUJD"
        );
        assert_eq!(
            c[1]["content"].as_array().unwrap().len(),
            2,
            "an image without bytes is left out"
        );
        let r = responses_input(&h, true);
        assert_eq!(r[0]["content"][1]["type"], "input_image");
        let a = anthropic_messages(&h, false);
        assert_eq!(a[0]["content"][0]["source"]["media_type"], "image/png");
        assert_eq!(a[0]["content"][1]["text"], "what is this?");
    }

    fn history() -> Vec<Msg> {
        vec![
            Msg::User("find my plan".into()),
            Msg::Assistant {
                text: "Looking.".into(),
                calls: vec![ToolCall {
                    id: "c1".into(),
                    name: "search_memory".into(),
                    arguments: json!({"q": "plan"}),
                    via: false,
                }],
                raw: None,
            },
            Msg::Tool {
                call_id: "c1".into(),
                name: "search_memory".into(),
                output: "[]".into(),
            },
        ]
    }

    #[test]
    fn chat_history_carries_tool_calls_and_results() {
        let m = chat_messages("sys", &history());
        assert_eq!(m[0]["role"], "system");
        assert_eq!(m[2]["tool_calls"][0]["function"]["name"], "search_memory");
        assert_eq!(
            m[2]["tool_calls"][0]["function"]["arguments"],
            "{\"q\":\"plan\"}"
        );
        assert_eq!(m[3]["role"], "tool");
        assert_eq!(m[3]["tool_call_id"], "c1");
    }

    #[test]
    fn responses_history_uses_function_call_items() {
        let m = responses_input(&history(), true);
        assert_eq!(m[2]["type"], "function_call");
        assert_eq!(m[3]["type"], "function_call_output");
        assert_eq!(m[3]["call_id"], "c1");
    }

    #[test]
    fn anthropic_history_alternates_and_puts_results_in_user_turns() {
        let m = anthropic_messages(&history(), true);
        assert_eq!(m.len(), 3);
        assert_eq!(m[1]["content"][1]["type"], "tool_use");
        assert_eq!(m[2]["role"], "user");
        assert_eq!(m[2]["content"][0]["type"], "tool_result");
    }

    #[test]
    fn claude_replies_with_thinking_go_back_exactly_unless_stripped() {
        let raw = json!([
            {"type": "thinking", "thinking": "Search first.", "signature": "sig=="},
            {"type": "tool_use", "id": "c1", "name": "search_memory", "input": {"q": "plan"}}
        ]);
        let mut h = history();
        if let Msg::Assistant { raw: r, .. } = &mut h[1] {
            *r = Some(raw.clone());
        }
        let kept = anthropic_messages(&h, true);
        assert_eq!(
            kept[1]["content"], raw,
            "replayed block for block, signature included"
        );
        let stripped = anthropic_messages(&h, false);
        assert!(stripped[1]["content"]
            .as_array()
            .unwrap()
            .iter()
            .all(|b| b["type"] != "thinking"));
        assert_eq!(stripped[1]["content"][1]["type"], "tool_use");
        assert!(
            reasoning_model("gpt-5.5")
                && reasoning_model("openai/o3-mini")
                && !reasoning_model("gpt-4.1")
        );
        assert!(rejects_field(
            "the provider answered 400: thinking: unknown field",
            "thinking"
        ));
        assert!(!rejects_field(
            "the provider answered 400: Invalid `signature` in `thinking` block",
            "thinking"
        ));
    }

    #[test]
    fn broken_tool_arguments_are_kept_rather_than_lost() {
        assert_eq!(args_value(""), json!({}));
        assert_eq!(args_value("{\"a\":1}"), json!({"a": 1}));
        assert_eq!(args_value("{oops"), json!({"_raw": "{oops"}));
    }
}
