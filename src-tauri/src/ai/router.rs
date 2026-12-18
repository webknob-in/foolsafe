use crate::ai::providers::{
    InferenceRequest, custom_base_url, endpoint_for_provider, stream_provider_response,
};
use crate::ai::sanitizer::StreamSanitizer;
use crate::config::secrets::{load_api_key, redact_sensitive_tokens};
use crate::config::settings::{LlmProviderId, ProviderRoute};
use serde::Serialize;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamDelta {
    pub request_id: String,
    pub kind: &'static str,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub text: Option<String>,
    pub error: Option<String>,
    pub latency_ms: Option<u64>,
}

/// Most time a chunk waits in [`ChunkBatcher`] before it is sent, checked when the next one arrives.
const BATCH_INTERVAL: Duration = Duration::from_millis(16);
/// A batch this long is sent at once.
const BATCH_CHARS: usize = 64;

/// Joins small `chunk` deltas so the answer window gets about one event per frame instead of one
/// per token. The first chunk of each route goes out at once (first-token latency), and any
/// other delta (`start`, `done`, `error`) first sends what is waiting, so no text is lost.
#[derive(Default)]
pub struct ChunkBatcher {
    pending: Option<StreamDelta>,
    last_flush: Option<Instant>,
}

impl ChunkBatcher {
    pub fn push(&mut self, delta: StreamDelta, mut send: impl FnMut(StreamDelta)) {
        if delta.kind != "chunk" {
            if let Some(waiting) = self.pending.take() {
                send(waiting);
            }
            if delta.kind == "start" {
                self.last_flush = None;
            }
            send(delta);
            return;
        }
        let pending = match self.pending.as_mut() {
            Some(waiting) => {
                if let (Some(text), Some(more)) = (waiting.text.as_mut(), delta.text.as_deref()) {
                    text.push_str(more);
                }
                if delta.latency_ms.is_some() {
                    waiting.latency_ms = delta.latency_ms;
                }
                waiting
            }
            None => self.pending.insert(delta),
        };
        let due = match self.last_flush {
            None => true,
            Some(at) => {
                pending.text.as_ref().map_or(0, String::len) >= BATCH_CHARS
                    || at.elapsed() >= BATCH_INTERVAL
            }
        };
        if due && let Some(batch) = self.pending.take() {
            self.last_flush = Some(Instant::now());
            send(batch);
        }
    }
}

pub(crate) fn provider_name(id: LlmProviderId) -> &'static str {
    match id {
        LlmProviderId::Gemini => "gemini",
        LlmProviderId::Groq => "groq",
        LlmProviderId::Openrouter => "openrouter",
        LlmProviderId::Openai => "openai",
        LlmProviderId::Anthropic => "anthropic",
        LlmProviderId::Ollama => "ollama",
        LlmProviderId::Custom => "custom",
    }
}

fn provider_label(id: LlmProviderId) -> &'static str {
    match id {
        LlmProviderId::Gemini => "Gemini",
        LlmProviderId::Groq => "Groq",
        LlmProviderId::Openrouter => "OpenRouter",
        LlmProviderId::Openai => "OpenAI",
        LlmProviderId::Anthropic => "Anthropic",
        LlmProviderId::Ollama => "Ollama",
        LlmProviderId::Custom => "Custom",
    }
}

/// True when the route has what it needs to run: a stored key for a cloud provider, or a real
/// Base URL for Custom (never the placeholder). Ollama needs nothing.
fn route_is_usable<F>(route: &ProviderRoute, has_key: &F) -> bool
where
    F: Fn(LlmProviderId) -> bool,
{
    match route.provider {
        LlmProviderId::Ollama => true,
        LlmProviderId::Custom => custom_base_url(route.base_url.as_deref()).is_some(),
        other => has_key(other),
    }
}

/// Picks the routes to try, in order. Only active routes that can run are used, so a route
/// with "Active" off never gets prompts while an active route can answer. When no active route
/// can run, cloud routes that are not active but have a stored key are a silent backup, so a
/// stored key never fails needlessly. Ollama and Custom routes run only when active.
pub fn select_candidate_routes_with<F>(routes: &[ProviderRoute], has_key: F) -> Vec<ProviderRoute>
where
    F: Fn(LlmProviderId) -> bool,
{
    let active: Vec<ProviderRoute> = routes
        .iter()
        .filter(|r| r.enabled && route_is_usable(r, &has_key))
        .cloned()
        .collect();
    if !active.is_empty() {
        return active;
    }
    let mut backup: Vec<ProviderRoute> = Vec::new();
    for route in routes {
        if !route.enabled
            && !matches!(
                route.provider,
                LlmProviderId::Ollama | LlmProviderId::Custom
            )
            && has_key(route.provider)
            && !backup.iter().any(|o| o.provider == route.provider)
        {
            backup.push(route.clone());
        }
    }
    backup
}

fn route_has_credentials_with<F>(route: &ProviderRoute, has_key: &F) -> bool
where
    F: Fn(LlmProviderId) -> bool,
{
    match route.provider {
        LlmProviderId::Ollama | LlmProviderId::Custom => {
            route.enabled && route_is_usable(route, has_key)
        }
        other => has_key(other),
    }
}

pub fn ai_routes_readiness_error_with<F>(routes: &[ProviderRoute], has_key: F) -> Option<String>
where
    F: Fn(LlmProviderId) -> bool,
{
    if routes.is_empty() {
        return Some(
            "No AI provider enabled. Enable a model in Settings -> AI Models.".to_string(),
        );
    }
    if routes
        .iter()
        .any(|route| route_has_credentials_with(route, &has_key))
    {
        return None;
    }
    let primary_route = routes.iter().find(|r| r.enabled).unwrap_or(&routes[0]);
    let primary = provider_label(primary_route.provider);
    Some(format!(
        "AI API key not set ({primary}). Open Settings -> AI Models to add a key or enable Ollama."
    ))
}

/// Returns an actionable setup error only when NO configured provider key or active local endpoint exists.
pub fn ai_routes_readiness_error(routes: &[ProviderRoute]) -> Option<String> {
    ai_routes_readiness_error_with(routes, |p| load_api_key(provider_name(p)).is_some())
}

/// The model to call for this request. A screenshot needs a vision model: Groq, Ollama and
/// Custom routes use their `vision_model` (none set: the route is skipped), while Gemini,
/// OpenAI, Anthropic and OpenRouter chat models read images themselves.
pub(crate) fn model_for_request(route: &ProviderRoute, has_image: bool) -> Option<String> {
    if !has_image {
        return Some(route.model.clone());
    }
    match route.provider {
        LlmProviderId::Groq | LlmProviderId::Ollama | LlmProviderId::Custom => route
            .vision_model
            .as_deref()
            .map(str::trim)
            .filter(|m| !m.is_empty())
            .map(str::to_string),
        _ => Some(route.model.clone()),
    }
}

/// The cheap address used to open a connection to a route's host ahead of a request. No key is
/// sent; a 401 still leaves a warm TLS/HTTP2 connection in the client's pool. Local Ollama has
/// no handshake worth saving, and a Custom route without a real Base URL is never contacted.
fn prewarm_url(route: &ProviderRoute) -> Option<String> {
    match route.provider {
        LlmProviderId::Ollama => None,
        LlmProviderId::Gemini => {
            Some("https://generativelanguage.googleapis.com/v1beta/models".to_string())
        }
        LlmProviderId::Custom if custom_base_url(route.base_url.as_deref()).is_none() => None,
        provider => {
            let endpoint = endpoint_for_provider(provider, route.base_url.as_deref(), &route.model);
            let base = endpoint
                .strip_suffix("/chat/completions")
                .or_else(|| endpoint.strip_suffix("/messages"))?;
            Some(format!("{base}/models"))
        }
    }
}

const PREWARM_MIN_GAP: Duration = Duration::from_secs(20);
static LAST_PREWARM: Mutex<Option<(String, Instant)>> = Mutex::new(None);

/// Opens a connection to the first route that would answer, in the background, so the real
/// request skips DNS, TCP and TLS setup. Called when Snap, Snip or the mic is pressed, after
/// start-up and after a key change. Repeats within 20 s for the same host are skipped.
pub fn prewarm_first_route(client: &reqwest::Client, routes: &[ProviderRoute]) {
    let candidates =
        select_candidate_routes_with(routes, |p| load_api_key(provider_name(p)).is_some());
    let Some(url) = candidates.first().and_then(prewarm_url) else {
        return;
    };
    if let Ok(mut last) = LAST_PREWARM.lock() {
        if let Some((prev, at)) = last.as_ref()
            && *prev == url
            && at.elapsed() < PREWARM_MIN_GAP
        {
            return;
        }
        *last = Some((url.clone(), Instant::now()));
    }
    let client = client.clone();
    tauri::async_runtime::spawn(async move {
        let _ = client
            .get(&url)
            .timeout(Duration::from_secs(10))
            .send()
            .await;
    });
}

/// Runs streaming inference across enabled routes in priority order with pre-token failover.
pub async fn run_with_failover<F>(
    client: &reqwest::Client,
    routes: &[ProviderRoute],
    request_id: &str,
    req: &InferenceRequest,
    first_token_timeout: Duration,
    mut emit: F,
) -> Result<(), String>
where
    F: FnMut(StreamDelta),
{
    let candidates =
        select_candidate_routes_with(routes, |p| load_api_key(provider_name(p)).is_some());
    if candidates.is_empty() {
        return Err("No AI providers configured".to_string());
    }

    let has_image = req.image_base64.is_some();
    // When no route names a vision model, try each route's own model as before rather than
    // failing a screenshot request outright.
    let any_vision = candidates
        .iter()
        .any(|r| model_for_request(r, true).is_some());
    let mut errors = Vec::new();

    for route in candidates {
        let p_name = provider_name(route.provider);
        let model = match model_for_request(&route, has_image && any_vision) {
            Some(model) => model,
            None => {
                errors.push(format!("{p_name}: no vision model set for screenshots"));
                continue;
            }
        };
        let key = load_api_key(p_name);
        if key.is_none()
            && route.provider != LlmProviderId::Ollama
            && route.provider != LlmProviderId::Custom
        {
            errors.push(format!("{p_name}: no API key stored"));
            continue;
        }

        let started = Instant::now();
        let mut sanitizer = StreamSanitizer::default();
        let mut emitted_any = false;
        let mut first_token_ms: Option<u64> = None;

        emit(StreamDelta {
            request_id: request_id.to_string(),
            kind: "start",
            provider: Some(p_name.to_string()),
            model: Some(model.clone()),
            text: None,
            error: None,
            latency_ms: None,
        });

        let got_first = AtomicBool::new(false);
        let result = {
            let stream = stream_provider_response(
                client,
                route.provider,
                &model,
                route.base_url.as_deref(),
                key.as_deref(),
                req,
                |raw| {
                    got_first.store(true, Ordering::Relaxed);
                    let clean = sanitizer.push(raw);
                    if !clean.is_empty() {
                        emitted_any = true;
                        if first_token_ms.is_none() {
                            first_token_ms = Some(started.elapsed().as_millis() as u64);
                        }
                        emit(StreamDelta {
                            request_id: request_id.to_string(),
                            kind: "chunk",
                            provider: None,
                            model: None,
                            text: Some(clean),
                            error: None,
                            latency_ms: first_token_ms,
                        });
                    }
                },
            );
            tokio::pin!(stream);
            // A provider that cannot connect, or sends nothing, used to hold the request for up
            // to 20 s (connect) or 120 s (read) before failover. Give up on it at the deadline;
            // once text flows the stream runs to the end.
            let deadline = tokio::time::sleep(first_token_timeout);
            tokio::pin!(deadline);
            tokio::select! {
                res = &mut stream => res,
                _ = &mut deadline => {
                    if got_first.load(Ordering::Relaxed) {
                        stream.await
                    } else {
                        Err(format!(
                            "no reply within {} s",
                            first_token_timeout.as_secs_f32()
                        ))
                    }
                }
            }
        };

        match result {
            Ok(()) => {
                let tail = sanitizer.flush();
                if !tail.is_empty() {
                    emit(StreamDelta {
                        request_id: request_id.to_string(),
                        kind: "chunk",
                        provider: None,
                        model: None,
                        text: Some(tail),
                        error: None,
                        latency_ms: first_token_ms,
                    });
                }
                emit(StreamDelta {
                    request_id: request_id.to_string(),
                    kind: "done",
                    provider: Some(p_name.to_string()),
                    model: Some(model.clone()),
                    text: None,
                    error: None,
                    latency_ms: Some(
                        first_token_ms.unwrap_or_else(|| started.elapsed().as_millis() as u64),
                    ),
                });
                return Ok(());
            }
            Err(err) => {
                let safe_err = redact_sensitive_tokens(&err);
                if emitted_any {
                    emit(StreamDelta {
                        request_id: request_id.to_string(),
                        kind: "error",
                        provider: Some(p_name.to_string()),
                        model: Some(model.clone()),
                        text: None,
                        error: Some(safe_err.clone()),
                        latency_ms: first_token_ms,
                    });
                    return Err(safe_err);
                }
                errors.push(format!("{p_name}: {safe_err}"));
            }
        }
    }

    let combined = format!("All AI routes failed: {}", errors.join(" | "));
    emit(StreamDelta {
        request_id: request_id.to_string(),
        kind: "error",
        provider: None,
        model: None,
        text: None,
        error: Some(combined.clone()),
        latency_ms: None,
    });
    Err(combined)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route(provider: LlmProviderId, base_url: Option<&str>, enabled: bool) -> ProviderRoute {
        ProviderRoute {
            provider,
            model: "model".to_string(),
            base_url: base_url.map(str::to_string),
            vision_model: None,
            enabled,
        }
    }

    #[test]
    fn select_candidate_routes_uses_only_active_routes_that_can_run() {
        let routes = vec![
            route(LlmProviderId::Gemini, None, false),
            route(LlmProviderId::Groq, None, true),
        ];
        // Both keys stored: the inactive Gemini route must not get the prompt.
        let picked = select_candidate_routes_with(&routes, |_| true);
        assert_eq!(picked.len(), 1);
        assert_eq!(picked[0].provider, LlmProviderId::Groq);
    }

    #[test]
    fn select_candidate_routes_with_falls_back_to_stored_key_route() {
        let routes = vec![
            route(LlmProviderId::Gemini, None, false),
            route(LlmProviderId::Groq, None, true),
        ];
        // The active Groq route has no key, so the stored Gemini key is the silent backup.
        let picked = select_candidate_routes_with(&routes, |p| p == LlmProviderId::Gemini);
        assert_eq!(picked.len(), 1);
        assert_eq!(picked[0].provider, LlmProviderId::Gemini);
    }

    #[test]
    fn inactive_or_placeholder_local_routes_never_get_prompts() {
        let defaults = crate::config::settings::AppSettings::default().routes;
        let mut all_off = defaults.clone();
        for r in &mut all_off {
            r.enabled = false;
        }
        // No route active and no key: nothing may run (before, every route was tried,
        // including the Custom placeholder https://api.example.com/v1).
        assert!(select_candidate_routes_with(&all_off, |_| false).is_empty());
        // A stored key used as backup never pulls in the inactive Ollama or Custom routes.
        let picked = select_candidate_routes_with(&all_off, |p| p == LlmProviderId::Openai);
        assert_eq!(picked.len(), 1);
        assert_eq!(picked[0].provider, LlmProviderId::Openai);

        // An active Custom route with the placeholder or an empty URL is skipped.
        let routes = vec![
            route(
                LlmProviderId::Custom,
                Some("https://api.example.com/v1"),
                true,
            ),
            route(LlmProviderId::Custom, Some("  "), true),
            route(LlmProviderId::Custom, None, true),
            route(LlmProviderId::Gemini, None, true),
        ];
        let picked = select_candidate_routes_with(&routes, |_| true);
        assert_eq!(picked.len(), 1);
        assert_eq!(picked[0].provider, LlmProviderId::Gemini);

        // A real Custom URL and an active Ollama route run without a key.
        let routes = vec![
            route(LlmProviderId::Custom, Some("https://llm.internal/v1"), true),
            route(LlmProviderId::Ollama, Some("http://127.0.0.1:11434"), true),
        ];
        assert_eq!(select_candidate_routes_with(&routes, |_| false).len(), 2);
    }

    #[test]
    fn readiness_error_allows_ollama_without_key() {
        let routes = vec![ProviderRoute {
            provider: LlmProviderId::Ollama,
            model: "qwen2.5-coder:7b".to_string(),
            base_url: Some("http://127.0.0.1:11434".to_string()),
            vision_model: None,
            enabled: true,
        }];
        assert_eq!(ai_routes_readiness_error_with(&routes, |_| false), None);
    }

    #[test]
    fn readiness_error_allows_any_stored_key_even_if_another_route_enabled() {
        let routes = vec![
            ProviderRoute {
                provider: LlmProviderId::Gemini,
                model: "gemini-2.5-flash".to_string(),
                base_url: None,
                vision_model: None,
                enabled: false,
            },
            ProviderRoute {
                provider: LlmProviderId::Groq,
                model: "llama-3.3-70b-versatile".to_string(),
                base_url: None,
                vision_model: None,
                enabled: true,
            },
        ];
        assert_eq!(
            ai_routes_readiness_error_with(&routes, |p| p == LlmProviderId::Gemini),
            None
        );
    }

    #[test]
    fn readiness_error_flags_placeholder_custom_route() {
        let routes = vec![ProviderRoute {
            provider: LlmProviderId::Custom,
            model: "llama-3.3-70b-instruct".to_string(),
            base_url: Some("https://api.example.com/v1".to_string()),
            vision_model: None,
            enabled: true,
        }];
        let err = ai_routes_readiness_error_with(&routes, |_| false)
            .expect("missing endpoint/key should fail");
        assert!(err.contains("Custom"));

        // Storing a custom key while leaving placeholder URL should still be flagged.
        let err_with_key = ai_routes_readiness_error_with(&routes, |p| p == LlmProviderId::Custom)
            .expect("placeholder custom URL should fail even with key");
        assert!(err_with_key.contains("Custom"));
    }

    #[test]
    fn select_candidate_routes_with_does_not_duplicate_when_all_disabled() {
        let routes = vec![ProviderRoute {
            provider: LlmProviderId::Gemini,
            model: "gemini-2.5-flash".to_string(),
            base_url: None,
            vision_model: None,
            enabled: false,
        }];
        let picked = select_candidate_routes_with(&routes, |p| p == LlmProviderId::Gemini);
        assert_eq!(picked.len(), 1);
    }
}
