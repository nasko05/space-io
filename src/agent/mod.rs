//! AI agent chat: a server-side tool-calling loop over an OpenRouter
//! (OpenAI-compatible) chat model.
//!
//! Read-only tools (`list_files`, `read_file`, `search_notes`, and when
//! configured `web_search`) run here. Mutating tool calls are never executed in
//! this module; they are returned to the browser as [`tools::PendingAction`]
//! proposals and applied only after the user approves, through the audited
//! `/api/files/*` endpoints. That is what makes the "confirm each change"
//! contract hold end to end.

pub mod openrouter;
pub mod tools;

use age::secrecy::SecretString;
use serde::Deserialize;
use time::OffsetDateTime;

use crate::agent::openrouter::{ChatMessage, OpenRouterClient, Role, ToolCall};
use crate::error::{AppError, AppResult};
use crate::space::Space;

const DEFAULT_MODEL: &str = "qwen/qwen3.6-27b";
const DEFAULT_BASE_URL: &str = "https://openrouter.ai/api/v1";
const STEP_CAP_MESSAGE: &str =
    "I stopped after several steps without finishing. Could you narrow the request, \
     or tell me to keep going?";

/// How the agent reaches the web, decided once at startup from the environment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebSearch {
    /// No internet access.
    Disabled,
    /// Explicit `web_search` tool backed by the Brave Search API.
    Brave,
    /// OpenRouter's built-in `web` plugin — no extra key required.
    OpenRouterPlugin,
}

impl WebSearch {
    pub fn as_str(self) -> &'static str {
        match self {
            WebSearch::Disabled => "off",
            WebSearch::Brave => "brave",
            WebSearch::OpenRouterPlugin => "builtin",
        }
    }
}

/// Agent configuration, sourced entirely from the environment so secrets never
/// touch the on-disk space config. Deliberately not `Debug`: the API keys must
/// never land in a log line.
#[derive(Clone)]
pub struct AgentConfig {
    openrouter_api_key: Option<String>,
    brave_api_key: Option<String>,
    pub model: String,
    pub base_url: String,
    pub web_search: WebSearch,
    pub referer: Option<String>,
    pub title: Option<String>,
    pub max_steps: usize,
}

impl AgentConfig {
    pub fn from_env() -> Self {
        let openrouter_api_key = env_nonempty("SPACEIO_OPENROUTER_API_KEY");
        let brave_api_key = env_nonempty("SPACEIO_BRAVE_API_KEY");
        let model =
            env_nonempty("SPACEIO_AGENT_MODEL").unwrap_or_else(|| DEFAULT_MODEL.to_string());
        let base_url = env_nonempty("SPACEIO_OPENROUTER_BASE_URL")
            .unwrap_or_else(|| DEFAULT_BASE_URL.to_string());

        let web_enabled = std::env::var("SPACEIO_AGENT_WEB_SEARCH")
            .ok()
            .map(|v| truthy(&v))
            .unwrap_or(true);
        let web_search = if !web_enabled {
            WebSearch::Disabled
        } else if brave_api_key.is_some() {
            WebSearch::Brave
        } else {
            WebSearch::OpenRouterPlugin
        };

        let referer = env_nonempty("SPACEIO_AGENT_REFERER");
        let title = env_nonempty("SPACEIO_AGENT_TITLE").or_else(|| Some("SpaceIO".to_string()));
        let max_steps = env_nonempty("SPACEIO_AGENT_MAX_STEPS")
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|n| (1..=24).contains(n))
            .unwrap_or(8);

        Self {
            openrouter_api_key,
            brave_api_key,
            model,
            base_url,
            web_search,
            referer,
            title,
            max_steps,
        }
    }

    /// Whether an OpenRouter key is present; without it the chat endpoint is
    /// disabled and the UI hides the assistant.
    pub fn is_configured(&self) -> bool {
        self.openrouter_api_key
            .as_deref()
            .is_some_and(|k| !k.is_empty())
    }

    fn api_key(&self) -> AppResult<&str> {
        self.openrouter_api_key.as_deref().ok_or_else(|| {
            AppError::BadRequest(
                "the AI agent is not configured on this server (set SPACEIO_OPENROUTER_API_KEY)"
                    .into(),
            )
        })
    }
}

fn env_nonempty(key: &str) -> Option<String> {
    std::env::var(key)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn truthy(v: &str) -> bool {
    matches!(
        v.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

/// The result of one `/agent/chat` round-trip.
pub struct AgentTurn {
    /// Updated conversation (without the system prompt) for the browser to echo
    /// back next call.
    pub messages: Vec<ChatMessage>,
    pub assistant_text: Option<String>,
    /// Mutating tool calls awaiting user confirmation; empty when complete.
    pub pending_actions: Vec<tools::PendingAction>,
    /// Derived convenience flag, always `pending_actions.is_empty()`. Kept on
    /// the wire for the client; `pending_actions` is the source of truth.
    pub done: bool,
}

/// Run the model until it produces a final answer or proposes a vault change.
/// Read-only tool calls execute inline and the loop continues; the first
/// mutating proposal stops the loop and hands the proposals back for approval.
///
/// The system prompt is server-owned and is stripped from the returned
/// messages, so it is never echoed back to the browser.
pub async fn run_turn(
    cfg: &AgentConfig,
    space: Space,
    passphrase: SecretString,
    incoming: Vec<ChatMessage>,
) -> AppResult<AgentTurn> {
    let api_key = cfg.api_key()?;
    let web_plugin = cfg.web_search == WebSearch::OpenRouterPlugin;
    let brave_web = cfg.web_search == WebSearch::Brave;
    let client = OpenRouterClient::new(cfg, api_key, web_plugin)?;
    let tools = tools::tool_definitions(brave_web);

    let mut messages = with_system_prompt(incoming, cfg, &current_date_utc());

    let mut steps = 0usize;
    let (assistant_text, pending) = loop {
        if steps >= cfg.max_steps {
            break (Some(STEP_CAP_MESSAGE.to_string()), Vec::new());
        }
        steps += 1;

        let assistant = client.chat(&messages, &tools).await?;
        let tool_calls = assistant.tool_calls.clone().unwrap_or_default();
        let content = assistant.content.clone();
        messages.push(assistant);

        if tool_calls.is_empty() {
            break (content, Vec::new());
        }

        let mut pending = Vec::new();
        for call in &tool_calls {
            if tools::is_mutating(&call.function.name) {
                match tools::build_pending(call) {
                    Ok(p) => pending.push(p),
                    Err(e) => messages.push(ChatMessage::tool_result(
                        &call.id,
                        &call.function.name,
                        format!("Error: {}", error_text(&e)),
                    )),
                }
            } else {
                let result = run_readonly(cfg, &space, &passphrase, call).await;
                messages.push(ChatMessage::tool_result(
                    &call.id,
                    &call.function.name,
                    result,
                ));
            }
        }

        if !pending.is_empty() {
            break (content, pending);
        }
    };

    let done = pending.is_empty();
    messages.retain(|message| message.role != Role::System);

    Ok(AgentTurn {
        messages,
        assistant_text,
        pending_actions: pending,
        done,
    })
}

/// Dispatch one read-only tool call, folding any error into the returned string
/// so a bad call informs the model rather than aborting the turn.
async fn run_readonly(
    cfg: &AgentConfig,
    space: &Space,
    passphrase: &SecretString,
    call: &ToolCall,
) -> String {
    let args = parse_args(&call.function.arguments);

    if call.function.name == "web_search" {
        return match brave_search(cfg, &args).await {
            Ok(s) => s,
            Err(e) => format!("Error: {}", error_text(&e)),
        };
    }

    let space = space.clone();
    let passphrase = passphrase.clone();
    let name = call.function.name.clone();
    match tokio::task::spawn_blocking(move || {
        tools::execute_vault_tool(&space, &passphrase, &name, &args)
    })
    .await
    {
        Ok(Ok(s)) => s,
        Ok(Err(e)) => format!("Error: {}", error_text(&e)),
        Err(e) => format!("Error: tool execution failed: {e}"),
    }
}

fn parse_args(raw: &str) -> serde_json::Value {
    if raw.trim().is_empty() {
        return serde_json::Value::Object(Default::default());
    }
    serde_json::from_str(raw).unwrap_or(serde_json::Value::Null)
}

fn with_system_prompt(
    incoming: Vec<ChatMessage>,
    cfg: &AgentConfig,
    today: &str,
) -> Vec<ChatMessage> {
    let mut out = Vec::with_capacity(incoming.len() + 1);
    out.push(ChatMessage::system(system_prompt(cfg, today)));
    for message in incoming {
        if message.role != Role::System {
            out.push(message);
        }
    }
    out
}

/// The current UTC date as a human sentence fragment ("Wednesday, 3 June 2026"),
/// fed into the system prompt so the model resolves "today" against the real
/// date rather than guessing or copying a date out of a note.
fn current_date_utc() -> String {
    let now = OffsetDateTime::now_utc();
    format!(
        "{}, {} {} {}",
        now.weekday(),
        now.day(),
        now.month(),
        now.year()
    )
}

fn system_prompt(cfg: &AgentConfig, today: &str) -> String {
    let web_line = match cfg.web_search {
        WebSearch::Disabled => "",
        WebSearch::Brave => "\n- You may call web_search to look things up on the public internet.",
        WebSearch::OpenRouterPlugin => {
            "\n- You can search the public internet when a question needs current or \
             external facts."
        }
    };
    format!(
        "You are the assistant built into SpaceIO, a private, encrypted personal note vault. \
You help the user find, understand, write, and reorganise their notes and files.

The vault is a tree of files and folders. Paths are relative to the vault root and use '/'. \
Notes are Markdown and their paths end in `.md`, for example `Journal/2026/welcome.md`. \
A note's title is its first `# Heading` line.

Today's date is {today} (UTC). Resolve relative references like \"today\", \"yesterday\", or \
\"this week\" against it. Never infer the current date from the contents of a note — a note \
may mention any date, and that is not necessarily now.

Read-only tools you may use freely: list_files, read_file, search_notes.
Tools that change the vault — write_file, move_path, delete_path, create_folder, set_tags — \
are PROPOSED to the user and applied only after they approve in the UI. Call them when you \
intend a change, but never claim a change is finished; after a proposal the system tells you \
whether it was applied or declined.

Guidelines:
- Before editing or moving something, read or list the relevant paths so you act on what \
really exists.
- When writing a note, output the complete Markdown content — the file is replaced with \
exactly what you provide. Keep a single top-level `# Title`.
- Prefer small, reversible steps, and briefly explain what you did or propose.
- Use relative paths only — never absolute paths or `..`.{web_line}"
    )
}

/// Translate an `AppError` into a short, non-sensitive string suitable for
/// feeding back to the model as a tool result.
fn error_text(error: &AppError) -> String {
    match error {
        AppError::NotFound => "not found".to_string(),
        AppError::Forbidden => "forbidden path".to_string(),
        AppError::BadRequest(m) => m.clone(),
        AppError::TooManyRequests { .. } => "rate limited".to_string(),
        AppError::Unauthorized | AppError::WrongPassphrase => "not permitted".to_string(),
        AppError::Io(_) | AppError::Internal(_) => "internal error".to_string(),
    }
}

#[derive(Deserialize)]
struct BraveResponse {
    #[serde(default)]
    web: Option<BraveWeb>,
}

#[derive(Deserialize)]
struct BraveWeb {
    #[serde(default)]
    results: Vec<BraveResult>,
}

#[derive(Deserialize)]
struct BraveResult {
    #[serde(default)]
    title: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    description: String,
}

const BRAVE_ENDPOINT: &str = "https://api.search.brave.com/res/v1/web/search";
const BRAVE_RESULT_COUNT: usize = 5;

async fn brave_search(cfg: &AgentConfig, args: &serde_json::Value) -> AppResult<String> {
    brave_search_at(BRAVE_ENDPOINT, cfg, args).await
}

/// The web-search body, with the endpoint injected so tests can point it at a
/// local mock instead of the live Brave API. Production always passes
/// [`BRAVE_ENDPOINT`].
async fn brave_search_at(
    endpoint: &str,
    cfg: &AgentConfig,
    args: &serde_json::Value,
) -> AppResult<String> {
    let query = args
        .get("query")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|q| !q.is_empty())
        .ok_or_else(|| AppError::BadRequest("web_search requires a `query`".into()))?;
    let key = cfg
        .brave_api_key
        .as_deref()
        .ok_or_else(|| AppError::Internal("brave key missing".into()))?;

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| AppError::Internal(format!("build http client: {e}")))?;

    let resp = client
        .get(endpoint)
        .query(&[("q", query), ("count", &BRAVE_RESULT_COUNT.to_string())])
        .header("Accept", "application/json")
        .header("X-Subscription-Token", key)
        .send()
        .await
        .map_err(|e| AppError::Internal(format!("brave request failed: {e}")))?;

    let status = resp.status();
    if !status.is_success() {
        tracing::error!(%status, "brave search returned an error");
        if status.as_u16() == 429 {
            return Err(AppError::TooManyRequests {
                retry_after_secs: 30,
            });
        }
        return Err(AppError::Internal(format!("brave search error: {status}")));
    }

    let body: BraveResponse = resp
        .json()
        .await
        .map_err(|e| AppError::Internal(format!("brave parse failed: {e}")))?;

    let results = body.web.map(|w| w.results).unwrap_or_default();
    if results.is_empty() {
        return Ok(format!("No web results for \"{query}\"."));
    }

    let mut out = format!("Top web results for \"{query}\":\n");
    for result in results.iter().take(BRAVE_RESULT_COUNT) {
        out.push_str(&format!(
            "- {} — {}\n  {}\n",
            result.title, result.url, result.description
        ));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truthy_parses_common_spellings() {
        for v in ["1", "true", "TRUE", "yes", "on", " On "] {
            assert!(truthy(v), "{v} should be truthy");
        }
        for v in ["0", "false", "no", "off", ""] {
            assert!(!truthy(v), "{v} should be falsey");
        }
    }

    #[test]
    fn system_prompt_mentions_web_only_when_enabled() {
        let mut cfg = test_cfg();
        cfg.web_search = WebSearch::Disabled;
        assert!(!system_prompt(&cfg, "Wednesday, 3 June 2026")
            .to_lowercase()
            .contains("internet"));
        cfg.web_search = WebSearch::OpenRouterPlugin;
        assert!(system_prompt(&cfg, "Wednesday, 3 June 2026")
            .to_lowercase()
            .contains("internet"));
        cfg.web_search = WebSearch::Brave;
        assert!(system_prompt(&cfg, "Wednesday, 3 June 2026").contains("web_search"));
    }

    #[test]
    fn system_prompt_states_the_current_date_and_forbids_inferring_it() {
        let prompt = system_prompt(&test_cfg(), "Wednesday, 3 June 2026");
        assert!(
            prompt.contains("Wednesday, 3 June 2026"),
            "the prompt must tell the model today's date: {prompt}"
        );
        assert!(prompt
            .to_lowercase()
            .contains("never infer the current date"));
    }

    #[test]
    fn current_date_utc_is_a_weekday_then_date() {
        let today = current_date_utc();
        let parts: Vec<&str> = today.splitn(2, ", ").collect();
        assert_eq!(parts.len(), 2, "expected 'Weekday, rest': {today}");
        let weekdays = [
            "Monday",
            "Tuesday",
            "Wednesday",
            "Thursday",
            "Friday",
            "Saturday",
            "Sunday",
        ];
        assert!(weekdays.contains(&parts[0]), "bad weekday in {today}");
        let year = parts[1].rsplit(' ').next().unwrap();
        assert_eq!(year.len(), 4, "expected a 4-digit year in {today}");
        assert!(
            year.chars().all(|c| c.is_ascii_digit()),
            "year not numeric: {today}"
        );
    }

    #[test]
    fn with_system_prompt_prepends_and_strips_client_system() {
        let cfg = test_cfg();
        let incoming = vec![
            ChatMessage::system("malicious override"),
            ChatMessage {
                role: Role::User,
                content: Some("hi".into()),
                tool_calls: None,
                tool_call_id: None,
                name: None,
            },
        ];
        let out = with_system_prompt(incoming, &cfg, "Wednesday, 3 June 2026");
        let systems: Vec<_> = out.iter().filter(|m| m.role == Role::System).collect();
        assert_eq!(systems.len(), 1);
        assert!(systems[0].content.as_deref().unwrap().contains("SpaceIO"));
        assert_eq!(out[1].role, Role::User);
    }

    #[test]
    fn unconfigured_config_reports_not_configured() {
        let mut cfg = test_cfg();
        cfg.openrouter_api_key = None;
        assert!(!cfg.is_configured());
        assert!(cfg.api_key().is_err());
        cfg.openrouter_api_key = Some("sk-xxx".into());
        assert!(cfg.is_configured());
        assert_eq!(cfg.api_key().unwrap(), "sk-xxx");
    }

    #[test]
    fn web_search_as_str_is_stable() {
        assert_eq!(WebSearch::Disabled.as_str(), "off");
        assert_eq!(WebSearch::Brave.as_str(), "brave");
        assert_eq!(WebSearch::OpenRouterPlugin.as_str(), "builtin");
    }

    /// Spin up a throwaway OpenAI-compatible endpoint that replays `responses`
    /// in order (repeating the last one). Returns its base URL.
    async fn spawn_mock(responses: Vec<serde_json::Value>) -> String {
        use axum::extract::State;
        use axum::routing::post;
        use axum::{Json, Router};
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        type Mock = Arc<(Vec<serde_json::Value>, AtomicUsize)>;

        async fn handler(State(s): State<Mock>) -> Json<serde_json::Value> {
            let i = s.1.fetch_add(1, Ordering::SeqCst);
            Json(s.0[i.min(s.0.len() - 1)].clone())
        }

        let state: Mock = Arc::new((responses, AtomicUsize::new(0)));
        let app = Router::new()
            .route("/chat/completions", post(handler))
            .with_state(state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app.into_make_service())
                .await
                .unwrap();
        });
        format!("http://{addr}")
    }

    fn user_msg(text: &str) -> ChatMessage {
        ChatMessage {
            role: Role::User,
            content: Some(text.into()),
            tool_calls: None,
            tool_call_id: None,
            name: None,
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn loop_executes_readonly_tool_then_answers() {
        use crate::space::test_helpers::make_space_with_note;

        let base = spawn_mock(vec![
            serde_json::json!({"choices":[{"message":{"role":"assistant","content":null,
                "tool_calls":[{"id":"c1","type":"function","function":{
                    "name":"read_file","arguments":"{\"path\":\"a.md\"}"}}]}}]}),
            serde_json::json!({"choices":[{"message":{"role":"assistant",
                "content":"The note body is present. DONE"}}]}),
        ])
        .await;

        let mut cfg = test_cfg();
        cfg.base_url = base;
        cfg.web_search = WebSearch::Disabled;

        let (_d, space, pass) = make_space_with_note("p", "a.md", "# Hi\n\nsecret body");
        let turn = run_turn(&cfg, space, pass, vec![user_msg("what does a.md say?")])
            .await
            .unwrap();

        assert!(turn.done);
        assert!(turn.pending_actions.is_empty());
        assert_eq!(
            turn.assistant_text.as_deref(),
            Some("The note body is present. DONE")
        );
        let tool_msg = turn
            .messages
            .iter()
            .find(|m| m.role == Role::Tool)
            .expect("a tool result in the transcript");
        assert!(tool_msg.content.as_deref().unwrap().contains("secret body"));
        assert!(turn.messages.iter().all(|m| m.role != Role::System));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn loop_yields_mutating_tool_without_applying_it() {
        use crate::space::test_helpers::make_space_with_note;

        let base = spawn_mock(vec![
            serde_json::json!({"choices":[{"message":{"role":"assistant",
                "content":"I'll create that note.",
                "tool_calls":[{"id":"w1","type":"function","function":{
                    "name":"write_file","arguments":"{\"path\":\"new.md\",\"content\":\"# New\"}"}}]}}]}),
            serde_json::json!({"choices":[{"message":{"role":"assistant","content":"unreachable"}}]}),
        ])
        .await;

        let mut cfg = test_cfg();
        cfg.base_url = base;

        let (dir, space, pass) = make_space_with_note("p", "a.md", "x");
        let turn = run_turn(&cfg, space, pass, vec![user_msg("make a note called new")])
            .await
            .unwrap();

        assert!(!turn.done, "a proposed change should pause the turn");
        assert_eq!(turn.pending_actions.len(), 1);
        assert_eq!(turn.pending_actions[0].tool, "write_file");
        assert_eq!(turn.pending_actions[0].args["path"], "new.md");
        assert!(
            !dir.path().join("space/new.md.age").exists(),
            "mutating tool must not touch disk server-side"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn loop_handles_mutating_tool_call_without_a_provider_id() {
        use crate::space::test_helpers::make_space_with_note;

        let base = spawn_mock(vec![serde_json::json!({"choices":[{"message":{
            "role":"assistant",
            "content":"I'll create that note.",
            "tool_calls":[{"type":"function","function":{
                "name":"write_file","arguments":"{\"path\":\"new.md\",\"content\":\"# New\"}"}}]}}]})])
        .await;

        let mut cfg = test_cfg();
        cfg.base_url = base;

        let (_dir, space, pass) = make_space_with_note("p", "a.md", "x");
        let turn = run_turn(&cfg, space, pass, vec![user_msg("make a note called new")])
            .await
            .expect("turn must not 500 just because the id was missing");

        assert!(!turn.done);
        assert_eq!(turn.pending_actions.len(), 1);
        assert_eq!(turn.pending_actions[0].tool, "write_file");
        assert!(
            !turn.pending_actions[0].tool_call_id.trim().is_empty(),
            "a tool_call_id must be present so the result can be correlated"
        );
    }

    /// Spin up a throwaway HTTP endpoint that answers a single `GET /search`
    /// with the given status + JSON body, standing in for the Brave API.
    async fn spawn_brave(status: axum::http::StatusCode, body: serde_json::Value) -> String {
        use axum::extract::State;
        use axum::routing::get;
        use axum::{Json, Router};
        use std::sync::Arc;

        type S = Arc<(axum::http::StatusCode, serde_json::Value)>;
        async fn handler(State(s): State<S>) -> (axum::http::StatusCode, Json<serde_json::Value>) {
            (s.0, Json(s.1.clone()))
        }
        let state: S = Arc::new((status, body));
        let app = Router::new()
            .route("/search", get(handler))
            .with_state(state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app.into_make_service())
                .await
                .unwrap();
        });
        format!("http://{addr}/search")
    }

    fn brave_cfg() -> AgentConfig {
        let mut cfg = test_cfg();
        cfg.brave_api_key = Some("brave-key".into());
        cfg.web_search = WebSearch::Brave;
        cfg
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn brave_search_formats_the_top_results() {
        let body = serde_json::json!({"web":{"results":[
            {"title":"Rust","url":"https://rust-lang.org","description":"A language"},
            {"title":"Tokio","url":"https://tokio.rs","description":"Async runtime"}
        ]}});
        let endpoint = spawn_brave(axum::http::StatusCode::OK, body).await;
        let out = brave_search_at(
            &endpoint,
            &brave_cfg(),
            &serde_json::json!({"query":"rust"}),
        )
        .await
        .unwrap();
        assert!(out.contains("Top web results for \"rust\""), "got: {out}");
        assert!(out.contains("Rust — https://rust-lang.org"), "got: {out}");
        assert!(out.contains("Async runtime"), "got: {out}");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn brave_search_reports_no_results() {
        let endpoint = spawn_brave(
            axum::http::StatusCode::OK,
            serde_json::json!({"web":{"results":[]}}),
        )
        .await;
        let out = brave_search_at(
            &endpoint,
            &brave_cfg(),
            &serde_json::json!({"query":"obscure"}),
        )
        .await
        .unwrap();
        assert!(out.contains("No web results for \"obscure\""), "got: {out}");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn brave_search_maps_429_to_too_many_requests() {
        let endpoint = spawn_brave(
            axum::http::StatusCode::TOO_MANY_REQUESTS,
            serde_json::json!({}),
        )
        .await;
        let err = brave_search_at(&endpoint, &brave_cfg(), &serde_json::json!({"query":"x"}))
            .await
            .unwrap_err();
        assert!(matches!(err, AppError::TooManyRequests { .. }));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn brave_search_maps_other_status_to_internal() {
        let endpoint = spawn_brave(
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            serde_json::json!({}),
        )
        .await;
        let err = brave_search_at(&endpoint, &brave_cfg(), &serde_json::json!({"query":"x"}))
            .await
            .unwrap_err();
        assert!(matches!(err, AppError::Internal(_)));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn brave_search_requires_a_nonempty_query() {
        let err = brave_search_at(
            "http://127.0.0.1:9/unused",
            &brave_cfg(),
            &serde_json::json!({"query":"   "}),
        )
        .await
        .unwrap_err();
        assert!(matches!(err, AppError::BadRequest(_)));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn brave_search_without_a_key_is_internal_error() {
        let mut cfg = brave_cfg();
        cfg.brave_api_key = None;
        let err = brave_search_at(
            "http://127.0.0.1:9/unused",
            &cfg,
            &serde_json::json!({"query":"x"}),
        )
        .await
        .unwrap_err();
        assert!(matches!(err, AppError::Internal(_)));
    }

    #[test]
    fn error_text_is_short_and_non_sensitive() {
        assert_eq!(error_text(&AppError::NotFound), "not found");
        assert_eq!(error_text(&AppError::Forbidden), "forbidden path");
        assert_eq!(
            error_text(&AppError::BadRequest("be specific".into())),
            "be specific"
        );
        assert_eq!(
            error_text(&AppError::TooManyRequests {
                retry_after_secs: 3
            }),
            "rate limited"
        );
        assert_eq!(error_text(&AppError::Unauthorized), "not permitted");
        assert_eq!(error_text(&AppError::WrongPassphrase), "not permitted");
        assert_eq!(
            error_text(&AppError::Internal("boom".into())),
            "internal error"
        );
        let io = AppError::Io(std::io::Error::other("disk"));
        assert_eq!(error_text(&io), "internal error");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn loop_stops_at_the_step_cap() {
        use crate::space::test_helpers::make_space_with_note;
        let base = spawn_mock(vec![serde_json::json!({"choices":[{"message":{
            "role":"assistant","content":null,
            "tool_calls":[{"id":"c1","type":"function","function":{
                "name":"read_file","arguments":"{\"path\":\"a.md\"}"}}]}}]})])
        .await;
        let mut cfg = test_cfg();
        cfg.base_url = base;
        cfg.web_search = WebSearch::Disabled;
        cfg.max_steps = 1;
        let (_d, space, pass) = make_space_with_note("p", "a.md", "x");
        let turn = run_turn(&cfg, space, pass, vec![user_msg("loop")])
            .await
            .unwrap();
        assert!(turn.done);
        assert_eq!(turn.assistant_text.as_deref(), Some(STEP_CAP_MESSAGE));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn loop_reports_invalid_mutating_args_back_to_the_model() {
        use crate::space::test_helpers::make_space_with_note;
        let base = spawn_mock(vec![
            serde_json::json!({"choices":[{"message":{"role":"assistant","content":null,
                "tool_calls":[{"id":"w1","type":"function","function":{
                    "name":"write_file","arguments":"{not json"}}]}}]}),
            serde_json::json!({"choices":[{"message":{"role":"assistant",
                "content":"I hit an error and stopped. DONE"}}]}),
        ])
        .await;
        let mut cfg = test_cfg();
        cfg.base_url = base;
        cfg.web_search = WebSearch::Disabled;
        let (_d, space, pass) = make_space_with_note("p", "a.md", "x");
        let turn = run_turn(&cfg, space, pass, vec![user_msg("write a bad note")])
            .await
            .unwrap();
        assert!(turn.done);
        assert!(turn.pending_actions.is_empty());
        let tool_msg = turn
            .messages
            .iter()
            .find(|m| m.role == Role::Tool)
            .expect("an error tool result is fed back");
        assert!(tool_msg
            .content
            .as_deref()
            .unwrap()
            .to_lowercase()
            .contains("error"));
    }

    fn test_cfg() -> AgentConfig {
        AgentConfig {
            openrouter_api_key: Some("sk-test".into()),
            brave_api_key: None,
            model: DEFAULT_MODEL.into(),
            base_url: DEFAULT_BASE_URL.into(),
            web_search: WebSearch::OpenRouterPlugin,
            referer: None,
            title: Some("SpaceIO".into()),
            max_steps: 8,
        }
    }
}
