//! Auto-answer for the interviewer (speaker audio). A finished interviewer turn goes to the AI
//! without a click. With Deepgram Flux the request starts at the early end-of-turn guess, with
//! its output held back: a `Resumed` drops it, and the confirmed turn shows it when its words
//! match the guess, or starts a fresh request when they do not.

use crate::ai::router::ai_routes_readiness_error;
use crate::pipeline::InterviewerTurn;
use crate::{AppState, StreamDispatchRequest, dispatch_answer_prompt, next_request_id};
use std::sync::Mutex;
use tauri::{AppHandle, Manager};
use tokio::sync::watch;
use tracing::{info, warn};

/// A request started on an early guess, not shown yet.
struct Guess {
    text: String,
    release: watch::Sender<bool>,
    task: tokio::task::JoinHandle<()>,
}

#[derive(Default)]
pub struct AutoAnswer {
    guess: Mutex<Option<Guess>>,
}

impl AutoAnswer {
    /// Drops a guessed request that was not shown (panic wipe, setting off, speaker resumed).
    pub fn cancel(&self) {
        if let Some(guess) = self.take() {
            guess.task.abort();
        }
    }

    fn take(&self) -> Option<Guess> {
        self.guess.lock().ok().and_then(|mut slot| slot.take())
    }

    fn store(&self, guess: Guess) {
        match self.guess.lock() {
            Ok(mut slot) => {
                if let Some(old) = slot.replace(guess) {
                    old.task.abort();
                }
            }
            Err(_) => guess.task.abort(),
        }
    }
}

/// Handles one interviewer turn event from the voice worker.
pub fn handle_turn(app: &AppHandle, turn: InterviewerTurn) {
    let state = app.state::<AppState>();
    let enabled = state
        .settings
        .lock()
        .map(|s| s.auto_answer_interviewer)
        .unwrap_or(false);
    if !enabled {
        state.auto_answer.cancel();
        return;
    }
    match turn {
        InterviewerTurn::Eager(text) => {
            let (release, release_rx) = watch::channel(false);
            let task = start_answer(app, text.clone(), Some(release_rx));
            state.auto_answer.store(Guess {
                text,
                release,
                task,
            });
        }
        InterviewerTurn::Resumed => state.auto_answer.cancel(),
        InterviewerTurn::Final(text) => {
            if let Some(guess) = state.auto_answer.take() {
                // A guess that already ended (gave up waiting, or never started) cannot show.
                if same_words(&guess.text, &text) && !guess.task.is_finished() {
                    let _ = guess.release.send(true);
                    return;
                }
                guess.task.abort();
            }
            // Detached: the answer streams to the deck like a clicked one.
            drop(start_answer(app, text, None));
        }
    }
}

fn start_answer(
    app: &AppHandle,
    text: String,
    release: Option<watch::Receiver<bool>>,
) -> tokio::task::JoinHandle<()> {
    let app = app.clone();
    // Called from the voice worker, which runs on Tauri's tokio runtime.
    tokio::spawn(async move {
        let state = app.state::<AppState>();
        let routes = state
            .settings
            .lock()
            .map(|s| s.routes.clone())
            .unwrap_or_default();
        if let Some(err) = ai_routes_readiness_error(&routes) {
            warn!(error = %err, "auto-answer skipped: no AI route is ready");
            return;
        }
        let session_id = state
            .chats
            .lock()
            .map(|c| c.active_session_id.clone())
            .unwrap_or_default();
        let guessed = release.is_some();
        let res = dispatch_answer_prompt(
            &app,
            &state,
            StreamDispatchRequest {
                session_id,
                request_id: next_request_id("voice"),
                preview_prompt: text.clone(),
                prompt: text,
                source: "voice".to_string(),
                ocr_elapsed_ms: None,
                image_jpeg: None,
                loading_card_shown: false,
                release,
            },
        )
        .await;
        match res {
            Err(err) if guessed => info!(reason = %err, "auto-answer guess dropped"),
            Err(err) => warn!(error = %err, "auto-answer failed"),
            Ok(()) => {}
        }
    })
}

/// True when two transcripts have the same words, ignoring case, spacing and punctuation
/// (Flux may punctuate the confirmed turn differently from the guess).
fn same_words(a: &str, b: &str) -> bool {
    let words = |s: &str| {
        s.split_whitespace()
            .map(|w| {
                w.chars()
                    .filter(|c| c.is_alphanumeric())
                    .flat_map(char::to_lowercase)
                    .collect::<String>()
            })
            .filter(|w| !w.is_empty())
            .collect::<Vec<_>>()
    };
    words(a) == words(b)
}
