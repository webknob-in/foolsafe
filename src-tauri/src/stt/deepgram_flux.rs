//! Deepgram Flux streaming speech-to-text with turn detection.
//!
//! Streams 16 kHz mono audio to `wss://api.deepgram.com/v2/listen` and turns Flux `TurnInfo`
//! messages into the same events as the Gemini Live stream, plus the early end-of-turn guess
//! (`EagerFinal`) and its withdrawal (`Resumed`). The pipeline runs one stream per audio source,
//! so the speaker label stays correct.
//!
//! Protocol facts this module relies on (Deepgram Flux docs, December 2026):
//! - Flux works only on `/v2/listen`. Raw audio needs `encoding=linear16&sample_rate=16000`,
//!   sent as binary messages; 80 ms chunks are strongly recommended.
//! - Auth is the `Authorization: Token <key>` header, so the key never appears in a URL.
//! - The server sends `Connected`, then `TurnInfo` messages whose `event` is `Update`,
//!   `StartOfTurn`, `EagerEndOfTurn`, `TurnResumed` or `EndOfTurn`. `transcript` holds the
//!   whole text of the current turn. Fatal problems arrive as a message with `code` and
//!   `description`, then the socket closes.
//! - `{"type":"CloseStream"}` ends the stream without finalizing the open turn, so the last
//!   `Update` text counts as final.

use super::gemini_live::{LiveEvent, LiveInput};
use crate::config::settings::AppSettings;
use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use std::collections::VecDeque;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::time::{Instant, sleep_until, timeout};
use tokio_tungstenite::tungstenite::{
    self, Message,
    client::IntoClientRequest,
    http::{HeaderValue, StatusCode},
    protocol::CloseFrame,
};
use tracing::{info, warn};

const FLUX_ENDPOINT: &str = "wss://api.deepgram.com/v2/listen";
const SAMPLE_RATE: usize = 16_000;
/// 80 ms of audio per message, as the Flux docs recommend.
const CHUNK_SAMPLES: usize = 1_280;
/// Audio kept while a session connects or reconnects. Older audio is dropped first.
const MAX_BACKLOG_SAMPLES: usize = SAMPLE_RATE * 20;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Longest wait for the server to close after `CloseStream`.
const DRAIN_WAIT: Duration = Duration::from_secs(3);
const MAX_RECONNECT_ATTEMPTS: u32 = 5;
/// A session that stays up this long counts as healthy, so the retry count starts again.
const HEALTHY_SESSION: Duration = Duration::from_secs(30);
const CLOSE_STREAM: &str = r#"{"type":"CloseStream"}"#;
/// Confidence for `EndOfTurn` (Flux default).
const EOT_THRESHOLD: &str = "0.7";
/// Confidence for `EagerEndOfTurn`. Setting it turns the eager events on.
const EAGER_EOT_THRESHOLD: &str = "0.5";

/// Settings for one Flux stream. It has no `Debug`, so the API key cannot go to a log.
#[derive(Clone)]
pub struct FluxConfig {
    endpoint: String,
    api_key: String,
    model: &'static str,
    language_hint: Option<String>,
    /// Longest quiet time before Flux ends a turn on its own (the "Pause Wait Time" setting).
    eot_timeout_ms: u32,
    live_captions: bool,
}

impl FluxConfig {
    pub fn from_settings(api_key: String, settings: &AppSettings) -> Self {
        let (model, language_hint) = model_for_language(&settings.whisper_language);
        Self {
            endpoint: FLUX_ENDPOINT.to_string(),
            api_key,
            model,
            language_hint,
            eot_timeout_ms: settings.vad_silence_ms.clamp(500, 60_000),
            live_captions: settings.live_captions,
        }
    }

    fn url(&self) -> String {
        let mut url = format!(
            "{}?model={}&encoding=linear16&sample_rate={SAMPLE_RATE}&eot_threshold={EOT_THRESHOLD}&eager_eot_threshold={EAGER_EOT_THRESHOLD}&eot_timeout_ms={}",
            self.endpoint, self.model, self.eot_timeout_ms
        );
        if let Some(hint) = &self.language_hint {
            url.push_str("&language_hint=");
            url.push_str(hint);
        }
        url
    }
}

/// English uses `flux-general-en`. Any other language, or automatic detection, uses
/// `flux-general-multi`, with the base language code as a hint when one is set.
fn model_for_language(language: &str) -> (&'static str, Option<String>) {
    let code = language.trim().to_ascii_lowercase();
    let base: String = code
        .split(['-', '_'])
        .next()
        .unwrap_or_default()
        .chars()
        .filter(char::is_ascii_alphabetic)
        .collect();
    match base.as_str() {
        "" | "en" => ("flux-general-en", None),
        "auto" => ("flux-general-multi", None),
        _ => ("flux-general-multi", Some(base)),
    }
}

/// Little-endian 16-bit PCM bytes for one binary audio message.
fn pcm16(samples: &[f32]) -> Vec<u8> {
    let mut pcm = Vec::with_capacity(samples.len() * 2);
    for &sample in samples {
        let value = (sample.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        pcm.extend_from_slice(&value.to_le_bytes());
    }
    pcm
}

#[derive(Debug, PartialEq, Eq)]
enum TurnEvent {
    Update,
    EagerEnd,
    Resumed,
    End,
}

#[derive(Debug, PartialEq, Eq)]
enum ServerMessage {
    Connected,
    Turn {
        event: TurnEvent,
        transcript: String,
    },
    Fatal(String),
    Other,
}

fn parse_server_message(raw: &str) -> Option<ServerMessage> {
    let value: Value = serde_json::from_str(raw).ok()?;
    let kind = value
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let message = match kind {
        "Connected" => ServerMessage::Connected,
        "TurnInfo" => {
            let event = match value.get("event").and_then(Value::as_str) {
                Some("EagerEndOfTurn") => TurnEvent::EagerEnd,
                Some("TurnResumed") => TurnEvent::Resumed,
                Some("EndOfTurn") => TurnEvent::End,
                // `Update`, `StartOfTurn`, and any event added later.
                _ => TurnEvent::Update,
            };
            let transcript = value
                .get("transcript")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_string();
            ServerMessage::Turn { event, transcript }
        }
        "Error" | "FatalError" => {
            let field = |name: &str| {
                value
                    .get(name)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string()
            };
            ServerMessage::Fatal(with_settings_hint(format!(
                "Deepgram Flux error {}: {}",
                field("code"),
                field("description")
            )))
        }
        "Warning" => {
            warn!(message = %raw.chars().take(300).collect::<String>(), "Deepgram Flux warning");
            ServerMessage::Other
        }
        _ => ServerMessage::Other,
    };
    Some(message)
}

/// Text of the turn in progress and what was last sent for it.
#[derive(Default)]
struct TurnTracker {
    transcript: String,
    shown: String,
    eager_sent: bool,
}

impl TurnTracker {
    fn on_turn<F: FnMut(LiveEvent)>(&mut self, event: TurnEvent, transcript: String, emit: &mut F) {
        match event {
            TurnEvent::Update => self.update(transcript, emit),
            TurnEvent::EagerEnd => {
                self.update(transcript, emit);
                if !self.transcript.is_empty() {
                    self.eager_sent = true;
                    emit(LiveEvent::EagerFinal(self.transcript.clone()));
                }
            }
            TurnEvent::Resumed => {
                self.update(transcript, emit);
                if std::mem::take(&mut self.eager_sent) {
                    emit(LiveEvent::Resumed);
                }
            }
            TurnEvent::End => {
                if !transcript.is_empty() {
                    self.transcript = transcript;
                }
                self.finish(emit);
            }
        }
    }

    fn update<F: FnMut(LiveEvent)>(&mut self, transcript: String, emit: &mut F) {
        if transcript.is_empty() {
            return;
        }
        self.transcript = transcript;
        if self.transcript != self.shown {
            self.shown.clone_from(&self.transcript);
            emit(LiveEvent::Caption(self.transcript.clone()));
        }
    }

    /// Ends the open turn: its text becomes final. An early guess with no text to keep is
    /// withdrawn, so a prepared answer is dropped.
    fn finish<F: FnMut(LiveEvent)>(&mut self, emit: &mut F) {
        let text = std::mem::take(&mut self.transcript);
        self.shown.clear();
        let eager_sent = std::mem::take(&mut self.eager_sent);
        if !text.is_empty() {
            emit(LiveEvent::Final(text));
        } else if eager_sent {
            emit(LiveEvent::Resumed);
        }
    }
}

#[derive(Debug)]
enum SessionEnd {
    /// The stop request was handled and the session is closed.
    Finished,
    /// Network or server problem: connect again after a delay.
    Lost(String),
    /// Key, credit, or parameter problem: stop.
    Fatal(String),
}

struct SessionOutcome {
    end: SessionEnd,
    /// True when the server sent `Connected`.
    ready: bool,
}

type FluxSocket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

struct StreamState {
    backlog: VecDeque<f32>,
    turn: TurnTracker,
    finishing: bool,
}

impl StreamState {
    fn accept(&mut self, item: Option<LiveInput>) {
        match item {
            Some(LiveInput::Audio(samples)) => {
                self.backlog.extend(samples);
                let excess = self.backlog.len().saturating_sub(MAX_BACKLOG_SAMPLES);
                if excess > 0 {
                    self.backlog.drain(..excess);
                }
            }
            Some(LiveInput::Finish) | None => self.finishing = true,
        }
    }

    /// Next audio chunk to send: a full 80 ms chunk, or the remainder when `all` is set.
    fn take_chunk(&mut self, all: bool) -> Option<Vec<f32>> {
        if self.backlog.len() >= CHUNK_SAMPLES || (all && !self.backlog.is_empty()) {
            let count = self.backlog.len().min(CHUNK_SAMPLES);
            Some(self.backlog.drain(..count).collect())
        } else {
            None
        }
    }

    /// Keeps reading audio for `wait` (or until a stop request) while no session is open.
    async fn buffer_input_for(
        &mut self,
        input: &mut mpsc::UnboundedReceiver<LiveInput>,
        wait: Duration,
    ) {
        let deadline = Instant::now() + wait;
        while !self.finishing {
            tokio::select! {
                item = input.recv() => self.accept(item),
                _ = sleep_until(deadline) => return,
            }
        }
    }
}

/// Runs one Flux stream until a stop request is handled, the input closes, or a fatal error
/// occurs. `emit` receives captions (when live captions are on), early guesses and their
/// withdrawals, final turns, and at most one fatal error.
pub async fn run_stream<F>(
    config: FluxConfig,
    mut input: mpsc::UnboundedReceiver<LiveInput>,
    mut emit: F,
) where
    F: FnMut(LiveEvent),
{
    let live_captions = config.live_captions;
    let mut emit = |event: LiveEvent| {
        if live_captions || !matches!(event, LiveEvent::Caption(_)) {
            emit(event);
        }
    };
    let mut state = StreamState {
        backlog: VecDeque::new(),
        turn: TurnTracker::default(),
        finishing: false,
    };
    let mut failures = 0u32;
    loop {
        let session_start = Instant::now();
        let outcome = match connect(&config).await {
            Ok(socket) => run_session(socket, &mut input, &mut state, &mut emit).await,
            Err(end) => SessionOutcome { end, ready: false },
        };
        if outcome.ready && session_start.elapsed() >= HEALTHY_SESSION {
            failures = 0;
        }
        // A turn left open by a closed session keeps its words as a final turn.
        state.turn.finish(&mut emit);
        match outcome.end {
            SessionEnd::Finished => return,
            SessionEnd::Fatal(message) => {
                emit(LiveEvent::Fatal(message));
                return;
            }
            SessionEnd::Lost(reason) => {
                if state.finishing {
                    return;
                }
                failures += 1;
                if failures > MAX_RECONNECT_ATTEMPTS {
                    emit(LiveEvent::Fatal(format!(
                        "Deepgram Flux stopped after {MAX_RECONNECT_ATTEMPTS} failed retries: {reason}"
                    )));
                    return;
                }
                let delay = reconnect_delay(failures);
                warn!(%reason, attempt = failures, delay_ms = delay.as_millis() as u64, "Deepgram Flux session lost, connecting again");
                state.buffer_input_for(&mut input, delay).await;
            }
        }
        if state.finishing && state.backlog.is_empty() {
            return;
        }
    }
}

fn reconnect_delay(attempt: u32) -> Duration {
    Duration::from_millis((500u64 << attempt.saturating_sub(1).min(4)).min(8_000))
}

async fn connect(config: &FluxConfig) -> Result<FluxSocket, SessionEnd> {
    let mut request = config
        .url()
        .into_client_request()
        .map_err(|err| SessionEnd::Fatal(format!("Deepgram Flux URL is not valid: {err}")))?;
    let mut key = HeaderValue::from_str(&format!("Token {}", config.api_key)).map_err(|_| {
        SessionEnd::Fatal(
            "The stored Deepgram key cannot be sent. Save the key again in Settings -> Audio & Whisper."
                .to_string(),
        )
    })?;
    key.set_sensitive(true);
    request.headers_mut().insert("authorization", key);
    // Same process default rustls provider as Gemini Live (see `gemini_live::connect`).
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    match timeout(CONNECT_TIMEOUT, tokio_tungstenite::connect_async(request)).await {
        Err(_) => Err(SessionEnd::Lost("connection timed out".to_string())),
        Ok(Err(err)) => Err(classify_connect_error(err)),
        Ok(Ok((socket, _response))) => Ok(socket),
    }
}

fn classify_connect_error(err: tungstenite::Error) -> SessionEnd {
    if let tungstenite::Error::Http(response) = &err {
        let status = response.status();
        let body = response
            .body()
            .as_deref()
            .map(String::from_utf8_lossy)
            .map(|text| text.trim().chars().take(200).collect::<String>())
            .unwrap_or_default();
        let message = if body.is_empty() {
            format!("Deepgram Flux refused the connection (HTTP {status})")
        } else {
            format!("Deepgram Flux refused the connection (HTTP {status}): {body}")
        };
        return if is_fatal_status(status) {
            SessionEnd::Fatal(with_settings_hint(message))
        } else {
            SessionEnd::Lost(message)
        };
    }
    SessionEnd::Lost(err.to_string())
}

fn is_fatal_status(status: StatusCode) -> bool {
    matches!(status.as_u16(), 400 | 401 | 402 | 403 | 404 | 429)
}

/// Close codes other than a normal close usually mean a passing network or server problem.
/// Reasons that name the key, credits, or the audio format do not recover by reconnecting.
fn classify_close(code: u16, reason: &str) -> SessionEnd {
    let reason = reason.trim();
    let lower = reason.to_ascii_lowercase();
    let detail = if reason.is_empty() {
        format!("close code {code}")
    } else {
        reason.to_string()
    };
    let fatal = [
        "auth",
        "credit",
        "balance",
        "insufficient",
        "quota",
        "invalid",
        "unsupported",
    ];
    if fatal.iter().any(|word| lower.contains(word)) {
        return SessionEnd::Fatal(with_settings_hint(format!(
            "Deepgram Flux closed the session: {detail}"
        )));
    }
    SessionEnd::Lost(format!("server closed the session ({code}): {detail}"))
}

fn with_settings_hint(message: String) -> String {
    let lower = message.to_ascii_lowercase();
    if lower.contains("401")
        || lower.contains("403")
        || lower.contains("auth")
        || lower.contains("credential")
    {
        format!("{message} Check the Deepgram key in Settings -> Audio & Whisper.")
    } else {
        message
    }
}

enum Frame {
    Message(ServerMessage),
    Ignore,
    End(SessionEnd),
}

fn read_frame(frame: Option<Result<Message, tungstenite::Error>>) -> Frame {
    let parse = |text: &str| parse_server_message(text).map_or(Frame::Ignore, Frame::Message);
    match frame {
        None => Frame::End(SessionEnd::Lost("server closed the connection".to_string())),
        Some(Err(err)) => Frame::End(SessionEnd::Lost(err.to_string())),
        Some(Ok(Message::Text(text))) => parse(text.as_str()),
        Some(Ok(Message::Binary(bytes))) => match std::str::from_utf8(&bytes) {
            Ok(text) => parse(text),
            Err(_) => Frame::Ignore,
        },
        Some(Ok(Message::Close(frame))) => Frame::End(close_end(frame.as_ref())),
        Some(Ok(_)) => Frame::Ignore,
    }
}

fn close_end(frame: Option<&CloseFrame>) -> SessionEnd {
    match frame {
        Some(frame) if u16::from(frame.code) == 1000 => SessionEnd::Finished,
        Some(frame) => classify_close(u16::from(frame.code), frame.reason.as_str()),
        None => SessionEnd::Lost("server closed the connection".to_string()),
    }
}

async fn run_session<F: FnMut(LiveEvent)>(
    socket: FluxSocket,
    input: &mut mpsc::UnboundedReceiver<LiveInput>,
    state: &mut StreamState,
    emit: &mut F,
) -> SessionOutcome {
    let (mut sink, mut stream) = socket.split();
    let mut ready = false;
    // Set after `CloseStream`: the time limit for the server to close.
    let mut drain_until: Option<Instant> = None;

    loop {
        if drain_until.is_none() {
            while let Some(chunk) = state.take_chunk(state.finishing) {
                if let Err(err) = sink.send(Message::binary(pcm16(&chunk))).await {
                    return SessionOutcome {
                        end: SessionEnd::Lost(format!("audio send failed: {err}")),
                        ready,
                    };
                }
            }
            if state.finishing {
                if sink.send(Message::text(CLOSE_STREAM)).await.is_err() {
                    return SessionOutcome {
                        end: SessionEnd::Finished,
                        ready,
                    };
                }
                drain_until = Some(Instant::now() + DRAIN_WAIT);
            }
        }

        let deadline = drain_until.unwrap_or_else(|| Instant::now() + Duration::from_secs(3600));
        tokio::select! {
            frame = stream.next() => match read_frame(frame) {
                Frame::Message(ServerMessage::Connected) => {
                    if !ready {
                        info!("Deepgram Flux session ready");
                    }
                    ready = true;
                }
                Frame::Message(ServerMessage::Turn { event, transcript }) => {
                    state.turn.on_turn(event, transcript, emit);
                }
                Frame::Message(ServerMessage::Fatal(message)) => {
                    return SessionOutcome { end: SessionEnd::Fatal(message), ready };
                }
                Frame::Message(ServerMessage::Other) | Frame::Ignore => {}
                Frame::End(end) => {
                    // After `CloseStream`, any close ends the stop normally. Before it, even a
                    // normal close means the session must open again.
                    let end = match (drain_until.is_some(), end) {
                        (true, _) => SessionEnd::Finished,
                        (false, SessionEnd::Finished) => {
                            SessionEnd::Lost("server closed the session".to_string())
                        }
                        (false, end) => end,
                    };
                    return SessionOutcome { end, ready };
                }
            },
            item = input.recv(), if !state.finishing => state.accept(item),
            _ = sleep_until(deadline), if drain_until.is_some() => {
                let _ = sink.send(Message::Close(None)).await;
                return SessionOutcome { end: SessionEnd::Finished, ready };
            }
        }
    }
}
