#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use bid_core::{
    config::{self, Settings},
    openrouter::{Client, Model, BASE_URL},
    render::{is_safe_url, render, Mode},
    session::{Message, Role, Store, Summary},
    sync::Sync,
};
use serde::Serialize;
use std::{
    collections::HashMap,
    fmt::Display,
    path::PathBuf,
    sync::Mutex,
    time::{Duration, Instant},
};
use tauri::{ipc::Channel, AppHandle, Emitter, Manager, State};
use tauri_plugin_opener::OpenerExt;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

/// How often a reply is redrawn while it arrives.
const REDRAW: Duration = Duration::from_millis(50);

struct App {
    data: PathBuf,
    store: Store,
    client: Client,
    sync: Sync,
    settings: Mutex<Settings>,
    running: Mutex<HashMap<Uuid, CancellationToken>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Start {
    sessions: Vec<Summary>,
    model: String,
    has_key: bool,
    key_error: Option<String>,
    repository: Option<String>,
}

/// Sent to the interface as the `sync` event.
#[derive(Clone, Default, Serialize)]
struct SyncState {
    running: bool,
    error: Option<String>,
    /// Something arrived from another device.
    received: bool,
}

#[derive(Clone, Serialize)]
struct Shown {
    role: Role,
    html: String,
    model: Option<String>,
    cost: Option<f64>,
    incomplete: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum Update {
    Started { session: Uuid, messages: Vec<Shown> },
    Text { html: String },
}

#[derive(Serialize)]
struct Outcome {
    messages: Vec<Shown>,
    error: Option<String>,
}

fn show(messages: &[Message]) -> Vec<Shown> {
    messages
        .iter()
        .map(|m| Shown {
            role: m.role,
            html: render(&m.text, if m.role == Role::User { Mode::Typed } else { Mode::Complete }),
            model: m.model.clone(),
            cost: m.usage.as_ref().and_then(|u| u.cost),
            incomplete: m.incomplete.clone(),
        })
        .collect()
}

fn text(e: impl Display) -> String {
    e.to_string()
}

/// Test settings, which release builds ignore.
fn debug_var(name: &str) -> Option<String> {
    if cfg!(debug_assertions) { std::env::var(name).ok() } else { None }
}

/// The system keyring can block, for example while it asks to be unlocked.
async fn keyring<T: Send + 'static>(
    action: impl FnOnce(keyring::Entry) -> keyring::Result<T> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(move || {
        keyring::Entry::new("break-it-down", "openrouter").and_then(action).map_err(|e| format!("System keyring: {e}"))
    })
    .await
    .map_err(text)?
}

async fn api_key() -> Result<Option<String>, String> {
    if let Some(key) = debug_var("BID_API_KEY") {
        return Ok(Some(key));
    }
    keyring(|entry| match entry.get_password() {
        Ok(key) => Ok(Some(key)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(e),
    })
    .await
}

#[tauri::command]
async fn start(app: State<'_, App>) -> Result<Start, String> {
    let (has_key, key_error) = match api_key().await {
        Ok(key) => (key.is_some(), None),
        Err(e) => (false, Some(e)),
    };
    let model = app.settings.lock().unwrap().model.clone();
    // Without git the app still works, it just can't sync.
    let repository = app.sync.remote().await.unwrap_or(None);
    Ok(Start { sessions: app.store.list().map_err(text)?, model, has_key, key_error, repository })
}

/// Syncs in the background, if a repository is connected.
#[tauri::command]
fn sync_now(handle: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let app = handle.state::<App>();
        if !matches!(app.sync.remote().await, Ok(Some(_))) {
            return;
        }
        let _ = handle.emit("sync", SyncState { running: true, ..Default::default() });
        let result = app.sync.sync().await;
        let received = matches!(result, Ok(true));
        let error = result.err().or_else(|| if received { reload_settings(&app).err() } else { None });
        let _ = handle.emit("sync", SyncState { running: false, error, received });
    });
}

fn reload_settings(app: &App) -> Result<(), String> {
    let mut settings = app.settings.lock().unwrap();
    *settings = Settings::load(&app.data).map_err(text)?;
    Ok(())
}

/// Connects to a repository, or disconnects when the address is empty.
#[tauri::command]
async fn set_repository(app: State<'_, App>, address: String) -> Result<Option<String>, String> {
    if address.trim().is_empty() {
        app.sync.disconnect().await?;
    } else {
        app.sync.connect(&address).await?;
        reload_settings(&app)?;
    }
    app.sync.remote().await
}

#[tauri::command]
fn current_model(app: State<'_, App>) -> String {
    app.settings.lock().unwrap().model.clone()
}

#[tauri::command]
async fn sessions(app: State<'_, App>) -> Result<Vec<Summary>, String> {
    app.store.list().map_err(text)
}

#[tauri::command]
async fn open_session(app: State<'_, App>, session: Uuid) -> Result<Vec<Shown>, String> {
    Ok(show(&app.store.load(session).map_err(text)?))
}

#[tauri::command]
async fn models(app: State<'_, App>) -> Result<Vec<Model>, String> {
    app.client.models().await
}

#[tauri::command]
async fn set_model(handle: AppHandle, app: State<'_, App>, model: String) -> Result<(), String> {
    {
        let mut settings = app.settings.lock().unwrap();
        let changed = Settings { model };
        changed.save(&app.data).map_err(text)?;
        *settings = changed;
    }
    sync_now(handle);
    Ok(())
}

/// Saves the key, or removes it when empty.
#[tauri::command]
async fn set_key(key: String) -> Result<bool, String> {
    let key = key.trim().to_string();
    keyring(move |entry| {
        if key.is_empty() {
            return match entry.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(false),
                Err(e) => Err(e),
            };
        }
        entry.set_password(&key).map(|_| true)
    })
    .await
}

#[tauri::command]
fn open_link(handle: tauri::AppHandle, url: String) -> Result<(), String> {
    if !is_safe_url(&url) {
        return Err("Only web and mail links can be opened".into());
    }
    handle.opener().open_url(url, None::<&str>).map_err(text)
}

#[tauri::command]
fn stop(app: State<'_, App>, session: Uuid) {
    if let Some(cancel) = app.running.lock().unwrap().get(&session) {
        cancel.cancel();
    }
}

/// Sends a message, or asks again for the last reply when there is no text.
#[tauri::command]
async fn send(
    handle: AppHandle,
    app: State<'_, App>,
    session: Option<Uuid>,
    message: Option<String>,
    updates: Channel<Update>,
) -> Result<Outcome, String> {
    let key = api_key().await?.ok_or("Add your OpenRouter API key in Settings first.")?;
    let new = session.is_none();
    let session = session.unwrap_or_else(Uuid::now_v7);

    let cancel = CancellationToken::new();
    {
        let mut running = app.running.lock().unwrap();
        if running.contains_key(&session) {
            return Err("A reply is already on its way in this chat.".into());
        }
        running.insert(session, cancel.clone());
    }
    let result = reply(&app, &key, session, new, message, &cancel, &updates).await;
    app.running.lock().unwrap().remove(&session);
    sync_now(handle);
    result
}

async fn reply(
    app: &App,
    key: &str,
    session: Uuid,
    new: bool,
    message: Option<String>,
    cancel: &CancellationToken,
    updates: &Channel<Update>,
) -> Result<Outcome, String> {
    let rules = config::tutor_rules(&app.data).map_err(text)?;
    let model = app.settings.lock().unwrap().model.clone();
    let mut history = if new { Vec::new() } else { app.store.load(session).map_err(text)? };
    match message {
        Some(typed) => {
            let message = Message::new(history.last().map(|m| m.id), Role::User, typed);
            app.store.append(session, &message).map_err(text)?;
            history.push(message);
        }
        // The new reply becomes a second branch, next to the old one.
        None if history.last().is_some_and(|m| m.role == Role::Assistant) => {
            history.pop();
        }
        None => {}
    }
    let Some(last) = history.last().map(|m| m.id) else { return Err("There is nothing to reply to.".into()) };
    let _ = updates.send(Update::Started { session, messages: show(&history) });

    let mut drawn: Option<Instant> = None;
    let reply = app
        .client
        .chat(key, &model, &rules, &history, cancel, |so_far| {
            if drawn.map_or(true, |at| at.elapsed() >= REDRAW) {
                drawn = Some(Instant::now());
                let _ = updates.send(Update::Text { html: render(so_far, Mode::Streaming) });
            }
        })
        .await;

    if reply.text.is_empty() {
        return Ok(Outcome { messages: show(&history), error: reply.incomplete });
    }
    let mut message = Message::new(Some(last), Role::Assistant, reply.text);
    message.model = Some(model);
    message.usage = reply.usage;
    message.incomplete = reply.incomplete;
    app.store.append(session, &message).map_err(|e| format!("The reply could not be saved: {e}"))?;
    history.push(message);
    Ok(Outcome { messages: show(&history), error: None })
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let (data, local) = match debug_var("BID_DATA_DIR") {
                Some(dir) => (PathBuf::from(&dir).join("data"), PathBuf::from(dir).join("local")),
                None => (app.path().app_data_dir()?.join("data"), app.path().app_config_dir()?),
            };
            let base = debug_var("BID_BASE_URL").unwrap_or_else(|| BASE_URL.into());
            app.manage(App {
                store: Store::new(&data, config::device_id(&local)?),
                client: Client::new(base)?,
                sync: Sync::new(&data),
                settings: Mutex::new(Settings::load(&data)?),
                running: Mutex::default(),
                data,
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            start, sync_now, set_repository, current_model, sessions, open_session, models, set_model, set_key, open_link, stop, send
        ])
        .run(tauri::generate_context!())
        .expect("the window could not be opened");
}

#[cfg(test)]
mod tests {
    /// Uses its own entry in the real keyring: `cargo test -p bid -- --ignored`.
    #[test]
    #[ignore = "needs an unlocked system keyring"]
    fn the_keyring_saves_and_forgets() {
        let entry = || keyring::Entry::new("break-it-down-test", "openrouter").unwrap();
        entry().set_password("secret").unwrap();
        assert_eq!(entry().get_password().unwrap(), "secret");
        entry().delete_credential().unwrap();
        assert!(matches!(entry().get_password(), Err(keyring::Error::NoEntry)));
    }
}
