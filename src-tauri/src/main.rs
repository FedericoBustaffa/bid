#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod microphone;

use bid_core::{
    antigravity, claude_code,
    chatgpt::{self, Access, Account},
    coding::{self, Exercise, Report, Workshop},
    abilities::{self, Ready, Ways},
    companion::{self, Network, News, Pairing},
    config::{self, Defaults, Place, Roles, Settings},
    exam::{Exam, Examiner, Progress},
    export,
    finder,
    handwriting::{self, Reading as Handwriting},
    helper::{self, Job, Kind, Order, Worker},
    import,
    learner::{self, Entry, Event, Events, Level, Source, Topic},
    lesson::{self, Lesson},
    library::{self, Library},
    material::{Material, PageRef, Reading},
    notes::{self, Vault},
    provider::{read_arguments, Client, Model, Provider, ToolResult, Tools},
    render::{is_safe_url, render, Mode},
    session::{self, Hit, Message, Recorded, Role, Store, Summary, Usage},
    sync::Sync,
    visual::{self, Easel, Trial, Visual},
    voice,
};
use microphone::Recording;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    fmt::Display,
    path::{Path, PathBuf},
    sync::{mpsc, Mutex},
    time::{Duration, Instant},
};
use tauri::{ipc::Channel, AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

/// How often a reply is redrawn while it arrives.
const REDRAW: Duration = Duration::from_millis(50);
/// How long the window may take to try out a visual, a little more than it gives itself.
const TRIAL: Duration = Duration::from_secs(10);

struct App {
    data: PathBuf,
    /// For what belongs to this device alone.
    local: PathBuf,
    cache: PathBuf,
    store: Store,
    events: Events,
    clients: HashMap<Provider, Client>,
    sync: Sync,
    settings: Mutex<Defaults>,
    running: Mutex<HashMap<Uuid, CancellationToken>>,
    /// Visuals being tried out in the window.
    trials: Mutex<HashMap<Uuid, mpsc::Sender<Trial>>>,
    /// Open while a tablet can send pages.
    pairing: Mutex<Option<Pairing>>,
    dictation: Mutex<Dictation>,
    /// The handwriting behind each message, until the app closes.
    pictures: Mutex<HashMap<Uuid, Vec<String>>>,
    /// The ChatGPT access token. Holding the lock also keeps two refreshes from running.
    chatgpt: tokio::sync::Mutex<Option<Access>>,
    /// Set while the browser is signing in.
    signing_in: Mutex<Option<CancellationToken>>,
    /// The files last searched in, so that the folders aren't read again at each letter.
    searched: Mutex<Option<(Place, Vec<String>)>>,
    /// Names this computer to OpenAI.
    device: String,
}

#[derive(Default)]
struct Dictation {
    recording: Option<Recording>,
    /// What was recorded, until it has been written down: a lost connection doesn't lose it.
    kept: Option<Vec<u8>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Start {
    sessions: Vec<Summary>,
    choice: Defaults,
    keys: Vec<KeyState>,
    repository: Option<String>,
}

/// Where a provider's key comes from, never the key itself.
#[derive(Serialize)]
struct KeyState {
    provider: Provider,
    name: &'static str,
    saved: bool,
    variable: Option<&'static str>,
    error: Option<String>,
    /// ChatGPT: the email that signed in here, if one ever did.
    account: Option<String>,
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
    id: Uuid,
    role: Role,
    html: String,
    /// As written, to copy or edit.
    source: String,
    editable: bool,
    provider: Option<Provider>,
    model: Option<String>,
    effort: Option<String>,
    usage: Option<Usage>,
    incomplete: Option<String>,
    lesson: Option<String>,
    note: Option<String>,
    files: Vec<String>,
    exam: Option<Progress>,
    /// The exercise to work on, only on the last message.
    exercise: Option<coding::Shown>,
    visuals: Vec<Visual>,
    records: Vec<ShownRecord>,
    plan: Option<ShownPlan>,
    pages: Vec<PageRef>,
    roles: Option<Roles>,
    jobs: Vec<ShownJob>,
}

/// What the helper did for a reply.
#[derive(Clone, Serialize)]
struct ShownJob {
    kind: Kind,
    title: String,
    /// What it reported, empty when it isn't for the student.
    html: String,
    failed: bool,
    provider: Provider,
    model: String,
    usage: Option<Usage>,
    sight: Option<Usage>,
    seconds: u64,
    pages: Vec<PageRef>,
    files: Vec<String>,
}

/// During an exam the student learns only that something is being prepared.
fn show_job(job: &Job, secret: bool) -> ShownJob {
    let open = !secret && (job.failed || job.kind == Kind::Research);
    ShownJob {
        kind: job.kind,
        title: if secret { PREPARING.into() } else { job.title.clone() },
        html: if open { render(&job.report, Mode::Complete) } else { String::new() },
        failed: job.failed,
        provider: job.by.provider,
        model: job.by.model.clone(),
        usage: job.usage.clone(),
        sight: job.sight.clone(),
        seconds: job.seconds,
        pages: if secret { Vec::new() } else { job.pages.clone() },
        files: if secret { Vec::new() } else { job.files.clone() },
    }
}

const PREPARING: &str = "The exam";

/// The graph of a lesson's topic, under the reply that proposes it or opens it.
#[derive(Clone, Serialize)]
struct ShownPlan {
    topic: Topic,
    current: Option<String>,
    proposed: bool,
}

/// Something the reply added to the learner memory.
#[derive(Clone, Serialize)]
struct ShownRecord {
    html: String,
    entries: Vec<Uuid>,
    undone: bool,
}

#[derive(Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum Update {
    Started { session: Uuid, messages: Vec<Shown> },
    Text { html: String },
    /// Asks the window to try a visual out, and call `visual_tried`.
    Try { visual: Visual },
    /// The helper is at work, and on what.
    Working { job: Kind, title: String, model: String, step: String },
    /// It has finished this one.
    Worked { job: ShownJob },
}

#[derive(Serialize)]
struct Outcome {
    messages: Vec<Shown>,
    error: Option<String>,
}

fn show(app: &App, messages: &[Message]) -> Result<Vec<Shown>, String> {
    let entries = match messages.iter().any(|m| !m.records.is_empty() || m.lesson.is_some()) {
        true => app.events.load().map_err(text)?,
        false => Vec::new(),
    };
    let undone = learner::retracted(&entries);
    let mut plans = plans(messages, &entries);
    let last = messages.last();
    let exercise = session::open_exercise(messages);
    // During an exam, what is recorded would say how it is going.
    let secret = last.and_then(|m| m.exam.as_ref()).is_some_and(|e| !e.finished);
    let record = |r: &Recorded| ShownRecord {
        html: inline(&r.label),
        entries: r.entries.clone(),
        undone: r.entries.iter().all(|e| undone.contains(e)),
    };
    Ok(messages
        .iter()
        .map(|m| Shown {
            id: m.id,
            role: m.role,
            source: m.text.clone(),
            editable: m.editable(),
            html: render(&m.text, if m.role == Role::User { Mode::Typed } else { Mode::Complete }),
            provider: m.written_with().map(|(provider, _)| provider),
            model: m.model.clone(),
            effort: m.effort.clone(),
            usage: m.usage.clone(),
            incomplete: m.incomplete.clone(),
            lesson: m.lesson.clone(),
            note: m.note.clone(),
            files: m.files.clone(),
            exam: m.exam.as_ref().map(Exam::progress),
            exercise: exercise.as_ref().filter(|_| last.is_some_and(|l| l.id == m.id)).map(Exercise::shown),
            visuals: m.visuals.clone(),
            records: if secret { Vec::new() } else { m.records.iter().map(record).collect() },
            plan: plans.remove(&m.id),
            pages: m.pages.clone(),
            roles: m.roles.clone(),
            jobs: m.jobs.iter().map(|j| show_job(j, secret)).collect(),
        })
        .collect())
}

/// The graphs to show in a lesson: every plan proposed, or else the topic when it is opened.
fn plans(messages: &[Message], entries: &[Entry]) -> HashMap<Uuid, ShownPlan> {
    let mut out = HashMap::new();
    for m in messages.iter().filter(|m| m.role == Role::Assistant) {
        let Some(id) = &m.lesson else { continue };
        let (topic, proposed) = match &m.plan {
            Some(plan) => (Lesson::new(m.id, id.clone(), None, entries.to_vec()).preview(plan).ok(), true),
            None if out.is_empty() && !id.is_empty() => (learner::state(entries, learner::now()).into_iter().find(|t| t.id == *id), false),
            None => continue,
        };
        let Some(mut topic) = topic else { continue };
        let current = lesson::current(&topic, m.concept.as_deref()).filter(|_| !proposed).map(|c| c.id.clone());
        topic.concepts.iter_mut().for_each(|c| c.history.clear());
        (topic.misconceptions, topic.questions, topic.review) = Default::default();
        present(&mut topic);
        out.insert(m.id, ShownPlan { topic, current, proposed });
    }
    out
}

/// Rendered without the paragraph around it.
fn inline(s: &str) -> String {
    render(s, Mode::Complete).trim().trim_start_matches("<p>").trim_end_matches("</p>").into()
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
    provider: Provider,
    action: impl FnOnce(keyring::Entry) -> keyring::Result<T> + Send + 'static,
) -> Result<T, String> {
    entry(provider.name().to_lowercase(), action).await
}

async fn entry<T: Send + 'static>(
    name: String,
    action: impl FnOnce(keyring::Entry) -> keyring::Result<T> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(move || {
        keyring::Entry::new("break-it-down", &name).and_then(action).map_err(|e| format!("System keyring: {e}"))
    })
    .await
    .map_err(text)?
}

async fn saved_key(provider: Provider) -> Result<Option<String>, String> {
    if let Some(key) = debug_var("BID_API_KEY") {
        return Ok(Some(key));
    }
    keyring(provider, read_entry).await
}

fn read_entry(entry: keyring::Entry) -> keyring::Result<Option<String>> {
    match entry.get_password() {
        Ok(key) => Ok(Some(key)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(e),
    }
}

/// An empty key forgets it.
fn write_entry(entry: keyring::Entry, key: &str) -> keyring::Result<()> {
    if !key.is_empty() {
        return entry.set_password(key);
    }
    match entry.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(e),
    }
}

fn environment_key(provider: Provider) -> Option<(&'static str, String)> {
    provider.key_variables().iter().find_map(|name| {
        let key = std::env::var(name).ok()?.trim().to_string();
        (!key.is_empty()).then_some((*name, key))
    })
}

async fn saved_account() -> Result<Option<Account>, String> {
    let saved = keyring(Provider::ChatGPT, |entry| match entry.get_password() {
        Ok(saved) => Ok(Some(saved)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(e),
    })
    .await?;
    saved.map(|s| serde_json::from_str(&s).map_err(|_| "The saved ChatGPT sign-in can't be read".to_string())).transpose()
}

async fn save_account(account: &Account) -> Result<(), String> {
    let saved = serde_json::to_string(account).map_err(text)?;
    keyring(Provider::ChatGPT, move |entry| entry.set_password(&saved)).await
}

/// An access token for the signed-in plan, renewed when the last one runs out.
async fn plan_token(app: &App) -> Result<Option<String>, String> {
    let mut held = app.chatgpt.lock().await;
    if let Some(access) = held.as_ref().filter(|a| a.fresh()) {
        return Ok(Some(access.token.clone()));
    }
    *held = None;
    let Some(mut account) = saved_account().await?.filter(|a| a.refresh_token.is_some()) else { return Ok(None) };
    match chatgpt::refresh(chatgpt::AUTH, &mut account).await {
        Ok(access) => {
            save_account(&account).await?;
            let token = access.token.clone();
            *held = Some(access);
            Ok(Some(token))
        }
        Err(chatgpt::RefreshError::Ended) => {
            account.refresh_token = None;
            save_account(&account).await?;
            Err("Your ChatGPT sign-in has ended. Sign in again in Settings.".into())
        }
        Err(chatgpt::RefreshError::Other(e)) => Err(e),
    }
}

/// What to sign requests with: a key, or for ChatGPT the plan's token.
/// A key saved in the app wins over one in the environment.
async fn api_key(app: &App, provider: Provider) -> Result<Option<String>, String> {
    if provider == Provider::ChatGPT {
        return plan_token(app).await;
    }
    if let Some(program) = own_program(app, provider) {
        let (enabled, program, _) = program?;
        if !enabled {
            return Ok(None);
        }
        let name = if provider == Provider::Antigravity { "agy" } else { "claude" };
        let program = program.ok_or_else(|| format!("The `{name}` program was not found. Give its path in Settings."))?;
        return Ok(Some(program.to_string_lossy().into_owned()));
    }
    let from_environment = environment_key(provider).map(|(_, key)| key);
    match saved_key(provider).await {
        Ok(saved) => Ok(saved.or(from_environment)),
        Err(e) => from_environment.map(Some).ok_or(e),
    }
}

/// For a provider that is a program of the person's: whether it is on, where it was found,
/// and the path they gave.
fn own_program(app: &App, provider: Provider) -> Option<Result<(bool, Option<PathBuf>, String), String>> {
    Some(match provider {
        Provider::Antigravity => antigravity::Setup::load(&app.local).map(|s| (s.enabled, s.program(), s.path)),
        Provider::ClaudeCode => claude_code::Setup::load(&app.local).map(|s| (s.enabled, s.program(), s.path)),
        _ => return None,
    }
    .map_err(text))
}

async fn key_state(app: &App, provider: Provider) -> KeyState {
    // For such a program, `saved` says it is on and `account` where it is.
    if let Some(found) = own_program(app, provider) {
        let (enabled, program, path, error) = match found {
            Ok((enabled, program, path)) => (enabled, program, path, None),
            Err(e) => (false, None, String::new(), Some(e)),
        };
        let program = program.map(|p| p.to_string_lossy().into_owned());
        let error = error.or_else(|| (enabled && program.is_none()).then(|| "The program was not found. Give its path.".into()));
        let account = program.or_else(|| Some(path).filter(|p| !p.is_empty()));
        return KeyState { provider, name: provider.name(), saved: enabled, variable: None, error, account };
    }
    if provider == Provider::ChatGPT {
        let (account, error) = match saved_account().await {
            Ok(account) => (account, None),
            Err(e) => (None, Some(e)),
        };
        let saved = account.as_ref().is_some_and(|a| a.refresh_token.is_some());
        return KeyState { provider, name: provider.name(), saved, variable: None, error, account: account.map(|a| a.email) };
    }
    let (saved, error) = match saved_key(provider).await {
        Ok(key) => (key.is_some(), None),
        Err(e) => (false, Some(e)),
    };
    let variable = environment_key(provider).map(|(name, _)| name);
    KeyState { provider, name: provider.name(), saved, variable, error, account: None }
}

/// Signs in to ChatGPT in the browser. `other` starts afresh, to use another account.
#[tauri::command]
async fn sign_in(handle: AppHandle, app: State<'_, App>, other: bool) -> Result<KeyState, String> {
    let known = if other { None } else { saved_account().await? };
    let cancel = CancellationToken::new();
    if let Some(earlier) = app.signing_in.lock().unwrap().replace(cancel.clone()) {
        earlier.cancel();
    }
    let host = format!("urn:uuid:{}", app.device);
    let open = |url: &str| handle.opener().open_url(url, None::<&str>).map_err(|e| format!("The browser could not be opened: {e}"));
    let (account, access) = tokio::select! {
        _ = cancel.cancelled() => return Err("Sign-in cancelled".into()),
        done = chatgpt::sign_in(chatgpt::AUTH, &host, known.as_ref(), open) => done?,
    };
    let mut held = app.chatgpt.lock().await;
    save_account(&account).await?;
    *held = Some(access);
    drop(held);
    Ok(key_state(&app, Provider::ChatGPT).await)
}

/// Turns Antigravity on or off on this device. An empty path looks for the program.
#[tauri::command]
async fn set_antigravity(app: State<'_, App>, enabled: bool, path: String) -> Result<KeyState, String> {
    let mut path = path.trim().to_string();
    // The path that would be found anyway isn't kept, so that a moved program is found again.
    let found = antigravity::Setup::default().program();
    if found.is_some_and(|p| p.to_string_lossy() == path) {
        path.clear();
    }
    antigravity::Setup { enabled, path }.save(&app.local).map_err(text)?;
    Ok(key_state(&app, Provider::Antigravity).await)
}

/// The same for Claude Code.
#[tauri::command]
async fn set_claude_code(app: State<'_, App>, enabled: bool, path: String) -> Result<KeyState, String> {
    let mut path = path.trim().to_string();
    let found = claude_code::Setup::default().program();
    if found.is_some_and(|p| p.to_string_lossy() == path) {
        path.clear();
    }
    claude_code::Setup { enabled, path }.save(&app.local).map_err(text)?;
    Ok(key_state(&app, Provider::ClaudeCode).await)
}

#[tauri::command]
fn cancel_sign_in(app: State<'_, App>) {
    if let Some(cancel) = app.signing_in.lock().unwrap().take() {
        cancel.cancel();
    }
}

/// Forgets the tokens. The registration stays, to sign in again without a new one.
#[tauri::command]
async fn sign_out(app: State<'_, App>) -> Result<KeyState, String> {
    let mut held = app.chatgpt.lock().await;
    *held = None;
    if let Some(mut account) = saved_account().await? {
        let revoked = chatgpt::revoke(chatgpt::AUTH, &account).await;
        account.refresh_token = None;
        save_account(&account).await?;
        revoked.map_err(|e| format!("Signed out here, but OpenAI was not told: {e}. You can disconnect the app in ChatGPT's settings."))?;
    }
    drop(held);
    Ok(key_state(&app, Provider::ChatGPT).await)
}

fn missing(provider: Provider, otherwise: &str) -> String {
    match provider {
        Provider::Antigravity => format!("Turn on Antigravity in Settings, {otherwise}."),
        Provider::ClaudeCode => format!("Turn on Claude Code CLI in Settings, {otherwise}."),
        Provider::ChatGPT => format!("Sign in with ChatGPT in Settings, {otherwise}."),
        _ => format!("Add your {} API key in Settings, {otherwise}.", provider.name()),
    }
}

#[tauri::command]
async fn start(app: State<'_, App>) -> Result<Start, String> {
    let mut keys = Vec::new();
    for provider in Provider::ALL {
        keys.push(key_state(&app, provider).await);
    }
    let choice = app.settings.lock().unwrap().clone();
    // Without git the app still works, it just can't sync.
    let repository = app.sync.remote().await.unwrap_or(None);
    Ok(Start { sessions: app.store.list().map_err(text)?, choice, keys, repository })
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
        // Chats deleted on another device. The next sync sends it.
        if received {
            let _ = app.store.clear_deleted();
        }
        let error = result.err().or_else(|| if received { reload_settings(&app).err() } else { None });
        let _ = handle.emit("sync", SyncState { running: false, error, received });
    });
}

/// The newer version that can be installed, if there is one. Only the Windows installer updates itself.
#[tauri::command]
async fn check_update(handle: AppHandle) -> Result<Option<String>, String> {
    #[cfg(windows)]
    if !cfg!(debug_assertions) {
        use tauri_plugin_updater::UpdaterExt;
        let found = handle.updater().map_err(text)?.check().await.map_err(text)?;
        return Ok(found.map(|update| update.version));
    }
    let _ = handle;
    Ok(None)
}

/// Downloads the newer version and runs its installer, which closes the app and opens it again.
#[tauri::command]
async fn install_update(handle: AppHandle, app: State<'_, App>) -> Result<(), String> {
    if !app.running.lock().unwrap().is_empty() {
        return Err("A reply is still on its way. Update when it has arrived.".into());
    }
    #[cfg(windows)]
    {
        use tauri_plugin_updater::UpdaterExt;
        if let Some(update) = handle.updater().map_err(text)?.check().await.map_err(text)? {
            update.download_and_install(|_, _| {}, || {}).await.map_err(text)?;
        }
    }
    let _ = handle;
    Ok(())
}

fn reload_settings(app: &App) -> Result<(), String> {
    let mut settings = app.settings.lock().unwrap();
    *settings = Defaults::load(&app.data).map_err(text)?;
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
fn current_choice(app: State<'_, App>) -> Defaults {
    app.settings.lock().unwrap().clone()
}

#[tauri::command]
async fn sessions(app: State<'_, App>) -> Result<Vec<Summary>, String> {
    app.store.list().map_err(text)
}

#[tauri::command]
async fn rename_session(handle: AppHandle, app: State<'_, App>, session: Uuid, title: String) -> Result<(), String> {
    if title.trim().is_empty() {
        return Err("Write a name.".into());
    }
    app.store.rename(session, &title).map_err(text)?;
    sync_now(handle);
    Ok(())
}

#[tauri::command]
async fn search_sessions(app: State<'_, App>, query: String) -> Result<Vec<Hit>, String> {
    app.store.search(&query).map_err(text)
}

/// Saves a chat as Markdown in the downloads folder.
#[tauri::command]
async fn export_session(handle: AppHandle, app: State<'_, App>, session: Uuid) -> Result<String, String> {
    let (chat, messages) = app.store.open(session).map_err(text)?.ok_or("This chat was deleted.")?;
    download(&handle, &chat.title, "chat", "md", &export::markdown(&chat, &messages))
}

/// Deletes a chat on every device. What was learned in it stays.
#[tauri::command]
async fn delete_session(handle: AppHandle, app: State<'_, App>, session: Uuid) -> Result<(), String> {
    if app.running.lock().unwrap().contains_key(&session) {
        return Err("A reply is still on its way in this chat. Stop it first.".into());
    }
    app.store.delete(session).map_err(text)?;
    sync_now(handle);
    Ok(())
}

#[derive(Serialize)]
struct Fonts {
    text: Vec<String>,
    code: Vec<String>,
}

/// The fonts installed on this device, without the many made for one script or for symbols.
#[tauri::command]
async fn fonts() -> Result<Fonts, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let mut all = fontdb::Database::new();
        all.load_system_fonts();
        let (mut text, mut code) = (BTreeSet::new(), BTreeSet::new());
        for face in all.faces() {
            let Some((name, _)) = face.families.first() else { continue };
            let one_script = name.starts_with("Noto ") && !["Noto Sans", "Noto Serif", "Noto Sans Mono", "Noto Sans Display", "Noto Serif Display"].contains(&name.as_str());
            let symbols = ["Emoji", "Symbol", "Dingbats", "D050000L", "Awesome", "Icons"].iter().any(|word| name.contains(word));
            if one_script || symbols || name.starts_with('.') {
                continue;
            }
            if face.monospaced {
                code.insert(name.clone());
            }
            text.insert(name.clone());
        }
        Fonts { text: text.into_iter().collect(), code: code.into_iter().collect() }
    })
    .await
    .map_err(text)
}

#[tauri::command]
async fn open_session(app: State<'_, App>, session: Uuid) -> Result<Vec<Shown>, String> {
    show(&app, &app.store.load(session).map_err(text)?)
}

#[tauri::command]
async fn models(app: State<'_, App>, provider: Provider) -> Result<Vec<Model>, String> {
    let key = api_key(&app, provider).await?;
    let key = key.ok_or_else(|| missing(provider, "to use its models"))?;
    app.clients[&provider].models(Some(&key)).await
}

#[tauri::command]
async fn set_choice(handle: AppHandle, app: State<'_, App>, choice: Defaults) -> Result<(), String> {
    {
        let mut settings = app.settings.lock().unwrap();
        choice.save(&app.data).map_err(text)?;
        *settings = choice;
    }
    sync_now(handle);
    Ok(())
}

/// Saves the key, or removes it when empty.
#[tauri::command]
async fn set_key(app: State<'_, App>, provider: Provider, key: String) -> Result<KeyState, String> {
    keyring(provider, move |entry| write_entry(entry, key.trim())).await?;
    Ok(key_state(&app, provider).await)
}

const VOICE_KEY: &str = "deepgram";
const VOICE_VARIABLE: &str = "DEEPGRAM_API_KEY";

fn voice_variable() -> Option<String> {
    std::env::var(VOICE_VARIABLE).ok().map(|k| k.trim().to_string()).filter(|k| !k.is_empty())
}

#[derive(Serialize)]
struct VoiceKey {
    saved: bool,
    variable: Option<&'static str>,
    error: Option<String>,
}

#[tauri::command]
async fn voice_key() -> VoiceKey {
    let (saved, error) = match entry(VOICE_KEY.into(), read_entry).await {
        Ok(key) => (key.is_some(), None),
        Err(e) => (false, Some(e)),
    };
    VoiceKey { saved, variable: voice_variable().map(|_| VOICE_VARIABLE), error }
}

#[tauri::command]
async fn set_voice_key(key: String) -> Result<VoiceKey, String> {
    entry(VOICE_KEY.into(), move |entry| write_entry(entry, key.trim())).await?;
    Ok(voice_key().await)
}

/// Opens the microphone. The window hears how loud it is in the `voice` event.
#[tauri::command]
async fn start_recording(handle: AppHandle) -> Result<(), String> {
    // Opening it can take a while, and even ask the student.
    tauri::async_runtime::spawn_blocking(move || {
        let app = handle.state::<App>();
        let mut dictation = app.dictation.lock().unwrap();
        *dictation = Dictation::default();
        let window = handle.clone();
        dictation.recording = Some(Recording::start(move |hearing| drop(window.emit("voice", hearing)))?);
        Ok(())
    })
    .await
    .map_err(text)?
}

/// Stops and writes down what was said. If that fails it can be asked again.
#[tauri::command]
async fn finish_recording(handle: AppHandle) -> Result<String, String> {
    let theirs = handle.clone();
    let sound = tauri::async_runtime::spawn_blocking(move || {
        let app = theirs.state::<App>();
        let mut dictation = app.dictation.lock().unwrap();
        if let Some(recording) = dictation.recording.take() {
            let (samples, rate) = recording.finish();
            dictation.kept = Some(voice::wav(&samples, rate));
        }
        dictation.kept.clone()
    })
    .await
    .map_err(text)?
    .ok_or("Nothing was recorded.")?;
    let key = match entry(VOICE_KEY.into(), read_entry).await {
        Ok(saved) => saved.or_else(voice_variable),
        Err(e) => Some(voice_variable().ok_or(e)?),
    };
    let text = voice::transcribe(&key.ok_or("There is no Deepgram key. Add it in Settings, Providers.")?, sound).await?;
    handle.state::<App>().dictation.lock().unwrap().kept = None;
    Ok(text)
}

#[tauri::command]
async fn cancel_recording(handle: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || *handle.state::<App>().dictation.lock().unwrap() = Dictation::default()).await.map_err(text)
}

#[derive(Serialize)]
struct Knowledge {
    topics: Vec<Topic>,
    /// The first thing recorded, if any.
    first: Option<u64>,
}

/// The learner at a moment, with its text as HTML. Sheets are left out: `sheet` reads them.
#[tauri::command]
async fn knowledge(app: State<'_, App>, at: u64) -> Result<Knowledge, String> {
    let entries = app.events.load().map_err(text)?;
    let mut topics = learner::state(&entries, at);
    topics.iter_mut().for_each(present);
    Ok(Knowledge { topics, first: entries.first().map(|e| e.time) })
}

#[derive(Serialize)]
struct LessonMap {
    topic: Topic,
    /// The id of the concept being taught.
    current: Option<String>,
    /// Where each concept was started, by its id.
    starts: HashMap<String, ConceptStart>,
}

/// A reply in a chat.
#[derive(Clone, Serialize)]
struct ConceptStart {
    session: Uuid,
    message: Uuid,
}

/// Where the concepts were started: in the chat that is open, if they were there, or else in the
/// first lesson that has something on them.
fn starts(app: &App, topic: &Topic, entries: &[Entry], open: Option<Uuid>) -> HashMap<String, ConceptStart> {
    let gone = learner::retracted(entries);
    let mut about: HashMap<&str, HashSet<Uuid>> = HashMap::new();
    for entry in entries.iter().filter(|e| !gone.contains(&e.id)) {
        if let Event::Answered { concept, .. } | Event::Assessed { concept, .. } = &entry.event {
            about.entry(concept).or_default().insert(entry.id);
        }
    }
    let mut lessons: Vec<(u64, Uuid)> = topic.concepts.iter().flat_map(|c| &c.history).filter_map(|m| Some((m.time, m.session?))).collect();
    lessons.sort();
    let mut chats: Vec<(Uuid, Vec<Message>)> = Vec::new();
    for session in open.into_iter().chain(lessons.into_iter().map(|(_, session)| session)) {
        if chats.iter().any(|(known, _)| *known == session) {
            continue;
        }
        // One that was deleted has no messages. Exams test, they don't teach.
        let messages = app.store.load(session).unwrap_or_default();
        let exam = messages.last().is_some_and(|m| m.exam.is_some());
        chats.push((session, if exam { Vec::new() } else { messages }));
    }
    let find = |id: &str| chats.iter().find_map(|(session, messages)| {
        let message = session::started(messages, id, |entry| about.get(id).is_some_and(|all| all.contains(entry)))?;
        Some(ConceptStart { session: *session, message })
    });
    topic.concepts.iter().filter_map(|c| Some((c.id.clone(), find(&c.id)?))).collect()
}

/// Where a topic's concepts were started, for Knowledge.
#[tauri::command]
async fn concept_starts(app: State<'_, App>, topic: String) -> Result<HashMap<String, ConceptStart>, String> {
    let entries = app.events.load().map_err(text)?;
    let topics = learner::state(&entries, learner::now());
    Ok(topics.iter().find(|t| t.id == topic).map(|t| starts(&app, t, &entries, None)).unwrap_or_default())
}

/// The map of a lesson's topic, once it has one.
#[tauri::command]
async fn lesson_map(app: State<'_, App>, session: Uuid) -> Result<Option<LessonMap>, String> {
    let messages = app.store.load(session).map_err(text)?;
    let Some(last) = messages.last() else { return Ok(None) };
    let entries = app.events.load().map_err(text)?;
    let topics = learner::state(&entries, learner::now());
    let Some(mut topic) = topics.into_iter().find(|t| Some(&t.id) == last.lesson.as_ref()) else { return Ok(None) };
    let current = lesson::current(&topic, named(&messages).as_deref()).map(|c| c.id.clone());
    let starts = starts(&app, &topic, &entries, Some(session));
    present(&mut topic);
    Ok(Some(LessonMap { topic, current, starts }))
}

/// The concept the tutor's last reply was on.
fn named(messages: &[Message]) -> Option<String> {
    messages.iter().rev().find(|m| m.role == Role::Assistant)?.concept.clone()
}

/// Turns a topic's text into HTML.
fn present(topic: &mut Topic) {
    let html = |s: &mut String| *s = render(s, Mode::Complete);
    let short = |s: &mut String| *s = inline(s);
    topic.sheets.clear();
    short(&mut topic.goal);
    topic.review.iter_mut().for_each(short);
    topic.misconceptions.iter_mut().for_each(|m| short(&mut m.text));
    topic.questions.iter_mut().for_each(|q| html(&mut q.text));
    for concept in &mut topic.concepts {
        short(&mut concept.name);
        short(&mut concept.sources);
        concept.history.iter_mut().for_each(|h| html(&mut h.text));
    }
}

#[derive(Serialize)]
struct FolderState {
    folder: String,
    /// How many PDFs or notes are in it.
    files: usize,
    error: Option<String>,
}

/// None when no folder is chosen. One that isn't there is left out, unless there is no other.
fn material(app: &App) -> Result<Option<Material>, String> {
    let all = Place::Course.folders(&app.local).map_err(text)?;
    let Some(first) = all.first() else { return Ok(None) };
    Material::open_all(&all, app.cache.clone()).map(Some).map_err(|e| format!("{}: {e}", first.display()))
}

fn vault(app: &App) -> Result<Option<Vault>, String> {
    let all = Place::Vault.folders(&app.local).map_err(text)?;
    let Some(first) = all.first() else { return Ok(None) };
    Vault::open_all(&all).map(Some).map_err(|e| format!("{}: {e}", first.display()))
}

/// The folders chosen for something, and how many files there are in each.
#[tauri::command]
async fn folders(app: State<'_, App>, place: Place) -> Result<Vec<FolderState>, String> {
    let all = place.folders(&app.local).map_err(text)?;
    let cache = app.cache.clone();
    let look = move || all.iter().map(|folder| {
        let count = match place {
            Place::Course => Material::open(folder, cache.clone()).map_err(text).and_then(|m| Ok(m.files("")?.len())),
            Place::Vault => Vault::open(folder).map_err(text).and_then(|v| Ok(v.list()?.len())),
            Place::Other => library::readable(folder).map_err(text),
        };
        let (files, error) = count.map_or_else(|e| (0, Some(e)), |n| (n, None));
        FolderState { folder: folder.display().to_string(), files, error }
    }).collect();
    tauri::async_runtime::spawn_blocking(look).await.map_err(text)
}

/// Asks for a folder with the system's own window, and adds it, or puts it in the place of another.
/// None if the person closed the window.
#[tauri::command]
async fn choose_folder(handle: AppHandle, app: State<'_, App>, place: Place, instead: Option<PathBuf>) -> Result<Option<Vec<FolderState>>, String> {
    let known = place.folders(&app.local).map_err(text)?;
    let near = instead.as_deref().or_else(|| known.last().and_then(|f| f.parent())).filter(|f| f.is_dir()).map(PathBuf::from);
    let mut window = handle.dialog().file().set_title("Choose a folder");
    if let Some(start) = near.or_else(|| handle.path().home_dir().ok()) {
        window = window.set_directory(start);
    }
    let (tell, told) = tokio::sync::oneshot::channel();
    window.pick_folder(move |picked| {
        let _ = tell.send(picked);
    });
    let Some(picked) = told.await.map_err(text)? else { return Ok(None) };
    let picked = picked.into_path().map_err(text)?;
    if place == Place::Other && holds_everything(&picked, handle.path().home_dir().ok().as_deref()) {
        return Err("This would give the helper everything you have. Choose the folders with your study material.".into());
    }
    // Read again, since it may have changed while the window was open.
    let mut all = place.folders(&app.local).map_err(text)?;
    put_folder(&mut all, picked, instead.as_deref())?;
    place.save(&app.local, &all).map_err(text)?;
    folders(app, place).await.map(Some)
}

/// The home folder, or one around it.
fn holds_everything(folder: &Path, home: Option<&Path>) -> bool {
    let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.into());
    let folder = real(folder);
    folder.parent().is_none() || home.is_some_and(|home| real(home).starts_with(&folder))
}

fn put_folder(all: &mut Vec<PathBuf>, folder: PathBuf, instead: Option<&Path>) -> Result<(), String> {
    let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.into());
    if all.iter().any(|f| Some(f.as_path()) != instead && real(f) == real(&folder)) {
        return Err(format!("{} is already in the list.", folder.display()));
    }
    match all.iter_mut().find(|f| Some(f.as_path()) == instead) {
        Some(old) => *old = folder,
        None => all.push(folder),
    }
    Ok(())
}

/// Only takes it off the list: the folder itself isn't touched.
#[tauri::command]
async fn remove_folder(app: State<'_, App>, place: Place, folder: PathBuf) -> Result<Vec<FolderState>, String> {
    let mut all = place.folders(&app.local).map_err(text)?;
    all.retain(|f| *f != folder);
    place.save(&app.local, &all).map_err(text)?;
    folders(app, place).await
}

/// The course files or notes that match, best first, or None when no folder is chosen.
#[tauri::command]
async fn find_files(app: State<'_, App>, place: Place, query: String) -> Result<Option<Vec<String>>, String> {
    // Every search starts with no words, when its window opens.
    let known = app.searched.lock().unwrap().clone().filter(|(of, _)| *of == place && !query.trim().is_empty());
    let all = match (known, place) {
        (Some((_, paths)), _) => Some(paths),
        (None, Place::Course) => material(&app)?.map(|m| m.files("")).transpose()?,
        (None, Place::Vault) => vault(&app)?.map(|v| v.list()).transpose()?,
        (None, Place::Other) => None,
    };
    *app.searched.lock().unwrap() = all.clone().map(|paths| (place, paths));
    Ok(all.map(|paths| finder::find(&query, paths, 200)))
}

/// All that the helper may read on this device.
fn library(app: &App) -> Library {
    // What is wrong with a folder is shown in Settings, and mustn't stop a reply.
    let place = |p: Place| p.folders(&app.local).unwrap_or_default();
    Library::open(place(Place::Course), place(Place::Vault), place(Place::Other), &app.cache)
}

/// A page as a picture, to check what the tutor cites.
#[tauri::command]
async fn page_picture(app: State<'_, App>, page: PageRef) -> Result<String, String> {
    let material = material(&app)?.ok_or("Choose your course folder in Settings to see this page.")?;
    let look = move || material.look(&page.file, &page.page.to_string());
    let (pictures, _) = tauri::async_runtime::spawn_blocking(look).await.map_err(text)??;
    pictures.into_iter().next().ok_or_else(|| "This page can't be shown.".into())
}

/// A typed path, where `~` is the home folder.
fn expand(handle: &AppHandle, folder: &str) -> Result<PathBuf, String> {
    let folder = folder.trim();
    let at_home = folder.strip_prefix("~/").or_else(|| folder.strip_prefix("~\\").filter(|_| cfg!(windows)));
    Ok(match at_home {
        Some(rest) => handle.path().home_dir().map_err(text)?.join(rest),
        None => folder.into(),
    })
}

#[tauri::command]
async fn sheet(app: State<'_, App>, topic: String, name: String) -> Result<String, String> {
    let topics = learner::state(&app.events.load().map_err(text)?, learner::now());
    let found = topics.iter().find(|t| t.id == topic).and_then(|t| t.sheets.get(&name));
    Ok(render(&import::sheet_markdown(found.ok_or("This sheet was not imported.")?), Mode::Complete))
}

/// Your own word on a concept, kept as evidence like everything else.
#[tauri::command]
async fn correct(handle: AppHandle, app: State<'_, App>, concept: String, level: Level) -> Result<(), String> {
    let entry = Entry::new(Event::Assessed { concept, level, by: Source::You, note: String::new() });
    app.events.append(&[entry], learner::now()).map_err(text)?;
    sync_now(handle);
    Ok(())
}

/// Takes back what a reply recorded.
#[tauri::command]
async fn undo(handle: AppHandle, app: State<'_, App>, entries: Vec<Uuid>) -> Result<(), String> {
    take_back(&app, entries)?;
    sync_now(handle);
    Ok(())
}

fn take_back(app: &App, entries: impl IntoIterator<Item = Uuid>) -> Result<(), String> {
    let undo: Vec<Entry> = entries.into_iter().map(|entry| Entry::new(Event::Retracted { entry })).collect();
    app.events.append(&undo, learner::now()).map_err(text)?;
    Ok(())
}

#[derive(Serialize)]
struct Imported {
    added: usize,
    warnings: Vec<String>,
}

#[tauri::command]
async fn import_learning(handle: AppHandle, app: State<'_, App>, folder: String) -> Result<Imported, String> {
    let folder = expand(&handle, &folder)?;
    let found = import::read(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let added = app.events.append(&found.entries, learner::now()).map_err(text)?;
    sync_now(handle);
    Ok(Imported { added, warnings: found.warnings })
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

/// Runs the student's code on the examples of the open exercise.
#[tauri::command]
async fn run_code(app: State<'_, App>, session: Uuid, code: String) -> Result<Report, String> {
    let exercise = session::open_exercise(&app.store.load(session).map_err(text)?).ok_or("This exercise is closed.")?;
    tauri::async_runtime::spawn_blocking(move || exercise.check(&code, false)).await.map_err(text)?
}

#[tauri::command]
fn visual_tried(app: State<'_, App>, visual: Uuid, trial: Trial) {
    if let Some(waiting) = app.trials.lock().unwrap().remove(&visual) {
        let _ = waiting.send(trial);
    }
}

/// Saves a visual in the downloads folder.
#[tauri::command]
async fn save_visual(handle: AppHandle, title: String, content: String, kind: String) -> Result<String, String> {
    if !["svg", "html"].contains(&kind.as_str()) {
        return Err("This can't be saved.".into());
    }
    download(&handle, &title, "visual", &kind, &content)
}

/// Writes a file in the downloads folder, never over another one, and returns its path.
fn download(handle: &AppHandle, title: &str, otherwise: &str, kind: &str, content: &str) -> Result<String, String> {
    let folder = match debug_var("BID_DATA_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => handle.path().download_dir().map_err(text)?,
    };
    let name = Some(import::slug(title)).filter(|n| !n.is_empty()).unwrap_or(otherwise.into());
    for n in 1..1000 {
        let path = folder.join(if n == 1 { format!("{name}.{kind}") } else { format!("{name}-{n}.{kind}") });
        match std::fs::File::create_new(&path) {
            Ok(mut file) => return std::io::Write::write_all(&mut file, content.as_bytes()).map(|_| path.display().to_string()).map_err(text),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("{}: {e}", path.display())),
        }
    }
    Err("There are too many files with this name.".into())
}

#[tauri::command]
fn networks() -> Result<Vec<Network>, String> {
    if debug_var("BID_LOCAL_PAIRING").is_some() {
        return Ok(vec![Network { name: "this computer".into(), address: std::net::Ipv4Addr::LOCALHOST }]);
    }
    companion::networks().map_err(text)
}

#[derive(Serialize)]
struct Paired {
    link: String,
    code: String,
}

/// Lets a tablet send pages. The window hears about them in the `companion` event.
#[tauri::command]
async fn pair(handle: AppHandle, app: State<'_, App>, network: Network) -> Result<Paired, String> {
    // The old one has to let go of the port first.
    let old = app.pairing.lock().unwrap().take();
    if let Some(old) = old {
        old.end().await;
    }
    let device = (!network.address.is_loopback()).then_some(companion::DEVICE_PORT);
    let pairing = companion::pair(&app.local, network.address, companion::PORT, device, move |news: News| {
        let _ = handle.emit("companion", news);
    })
    .await?;
    let paired = Paired { link: pairing.link.clone(), code: pairing.code.clone() };
    *app.pairing.lock().unwrap() = Some(pairing);
    Ok(paired)
}

/// Whether the code is on the screen, for devices to scan.
#[tauri::command]
fn seek_devices(app: State<'_, App>, on: bool) {
    if let Some(pairing) = &*app.pairing.lock().unwrap() {
        pairing.seek(on);
    }
}

#[tauri::command]
fn unpair(app: State<'_, App>) {
    app.pairing.lock().unwrap().take();
}

/// Reads a handwritten page. The student checks the text before it is sent.
#[tauri::command]
async fn read_handwriting(app: State<'_, App>, choice: Settings, pictures: Vec<String>) -> Result<Handwriting, String> {
    let Settings { provider, model, effort } = choice;
    let key = api_key(&app, provider).await?.ok_or_else(|| missing(provider, "or choose another model"))?;
    handwriting::read(&app.clients[&provider], &key, &model, effort.as_deref(), pictures).await
}

/// How a message the student is writing will look.
#[tauri::command]
fn preview(message: String) -> String {
    render(&message, Mode::Typed)
}

/// What to send, and what kind of session it is for when that is new.
#[derive(Deserialize)]
struct Ask {
    /// None asks again for the last reply.
    message: Option<String>,
    /// The earlier message that this one takes the place of.
    edit: Option<Uuid>,
    /// The student's code for the open exercise.
    code: Option<String>,
    /// Makes it a lesson, on the topic with this id if not empty.
    lesson: Option<String>,
    /// Makes it a review of this note, which is only read.
    note: Option<String>,
    exam: bool,
    /// The course files linked to the session.
    files: Vec<String>,
    /// Whether the model can look at pictures, and use tools.
    vision: bool,
    tools: bool,
    /// The handwritten pages the message was read from, and what reading them cost.
    pictures: Vec<String>,
    usage: Option<Usage>,
    /// What the student can use to answer, and has used.
    #[serde(default)]
    ways: Ways,
}

#[tauri::command]
async fn send(
    handle: AppHandle,
    app: State<'_, App>,
    session: Option<Uuid>,
    choice: Settings,
    roles: Roles,
    ask: Ask,
    updates: Channel<Update>,
) -> Result<Outcome, String> {
    let key = api_key(&app, choice.provider).await?.ok_or_else(|| missing(choice.provider, "or choose another model"))?;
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
    let result = reply(&app, &key, choice, roles, session, new, ask, &cancel, &updates).await;
    app.running.lock().unwrap().remove(&session);
    sync_now(handle);
    result
}

async fn reply(
    app: &App,
    key: &str,
    choice: Settings,
    roles: Roles,
    session: Uuid,
    new: bool,
    Ask { message, edit, code, lesson, note, exam, files, vision, tools: can_use_tools, pictures, usage, ways }: Ask,
    cancel: &CancellationToken,
    updates: &Channel<Update>,
) -> Result<Outcome, String> {
    let Settings { provider, model, effort } = choice.clone();
    let mut rules = format!("{}\n\n{}", config::tutor_rules(&app.data).map_err(text)?, abilities::APP);
    // What changes from one message to the next goes with the last one, so that the rest can be reused.
    let mut now_known: Vec<String> = Vec::new();
    let mut entries = app.events.load().map_err(text)?;
    let mut history = if new { Vec::new() } else { app.store.load(session).map_err(text)? };
    let dropped = match edit {
        Some(edited) => session::rewind(&mut history, edited)?,
        None => Vec::new(),
    };
    // Even the first message can be edited, and then it says what the session is about.
    let origin = history.last().or(dropped.first()).cloned();
    let note = origin.as_ref().map_or(note, |m| m.note.clone());
    // Read before anything is saved, so that a problem with it doesn't leave a message unanswered.
    let note_text = match &note {
        Some(path) => Some(vault(app)?.ok_or("Choose your notes folder in Settings to go on with this review.")?.read(path)?),
        None => None,
    };
    let exam = origin.as_ref().map_or_else(|| exam.then(Exam::default), |m| m.exam.clone());
    let attempt = match code {
        Some(code) => {
            let exercise = session::open_exercise(&history).ok_or("This exercise is closed.")?;
            let (attempt, code) = tauri::async_runtime::spawn_blocking(move || exercise.attempt(&code).map(|(a, _)| (a, code))).await.map_err(text)??;
            Some((attempt, code))
        }
        None => None,
    };
    let mut replaced: Vec<Uuid> = Vec::new();
    match message {
        Some(typed) => {
            let show_score = !exam.as_ref().is_some_and(|e| e.mock);
            let typed = attempt.as_ref().map_or(typed.clone(), |(attempt, code)| coding::message(&typed, code, attempt, show_score));
            let mut message = Message::new(history.last().map(|m| m.id), Role::User, typed);
            message.attempt = attempt.map(|(attempt, _)| attempt);
            message.exam = exam;
            // What was learned since an older message stays, and with it the topic.
            let last_turn = dropped.len() <= 2;
            let before = if last_turn { origin.as_ref() } else { dropped.last() };
            message.lesson = before.map_or(lesson, |m| m.lesson.clone());
            message.note = note.clone();
            message.files = files.clone();
            message.usage = usage;
            if !pictures.is_empty() {
                app.pictures.lock().unwrap().insert(message.id, pictures);
            } else if let Some(old) = dropped.first() {
                let mut pictures = app.pictures.lock().unwrap();
                if let Some(same) = pictures.get(&old.id).cloned() {
                    pictures.insert(message.id, same);
                }
            }
            app.store.append(session, &message).map_err(text)?;
            history.push(message);
            if last_turn {
                let undo: Vec<Uuid> = dropped.into_iter().flat_map(|m| m.records).flat_map(|r| r.entries).collect();
                entries.retain(|e| !undo.contains(&e.id));
                take_back(app, undo)?;
            }
        }
        // The new reply becomes a second branch, next to the old one.
        None if history.last().is_some_and(|m| m.role == Role::Assistant) => {
            let old = history.pop().expect("checked above");
            replaced = old.records.into_iter().flat_map(|r| r.entries).collect();
            entries.retain(|e| !replaced.contains(&e.id));
        }
        None => {}
    }
    let Some(last) = history.last_mut() else { return Err("There is nothing to reply to.".into()) };
    if let Some(pictures) = app.pictures.lock().unwrap().get(&last.id).filter(|_| vision) {
        last.pictures = pictures.clone();
        now_known.push(handwriting::CONTEXT.into());
    }
    let (last, topic, exam) = (last.id, last.lesson.clone(), last.exam.clone());
    let mut workshop = session::workshop(&history);

    let now = learner::now();
    let known = learner::summary(&learner::state(&entries, now));
    let mut examiner = exam.map(|exam| {
        let lesson = Lesson::new(session, exam.topic.clone(), None, entries.clone());
        Examiner::new(exam, lesson, std::mem::take(&mut workshop))
    });
    let mut lesson = topic.map(|topic| Lesson::new(session, topic, named(&history), entries));
    if let Some(lesson) = &mut lesson {
        lesson.must_propose = true;
        lesson.proposed = lesson::proposed(&history);
    }
    if examiner.is_some() {
        rules = format!("{rules}\n\n{}", config::PRACTICE);
    } else if lesson.is_some() {
        rules = format!("{rules}\n\n{}", config::TEACH);
    } else if note.is_some() {
        rules = format!("{rules}\n\n{}", config::REVIEW);
    } else {
        rules = format!("{rules}\n\n{}", config::CHAT);
    }
    // Free chats can have exercises too. Exams set their own, and reviews stay on the note.
    let codes = examiner.is_none() && (lesson.is_some() || (note.is_none() && can_use_tools));
    now_known.push(format!("Today is {}.\n\n{known}", learner::day(now)));
    // Who looks at pictures: the model chosen for it, or the tutor's own if it can.
    let eye = roles.vision.clone().or_else(|| vision.then(|| choice.clone()));
    let voice = voice_key().await;
    let chosen = |place: Place| place.folders(&app.local).is_ok_and(|f| !f.is_empty());
    let ready = Ready { sight: eye.is_some(), dictation: voice.saved || voice.variable.is_some(), tools: can_use_tools, course: chosen(Place::Course), notes: chosen(Place::Vault) };
    now_known.push(abilities::context(ready, &ways));
    let mut tools = Vec::new();
    let mut reading = Reading::default();
    if lesson.is_some() || examiner.is_some() || note.is_some() {
        // A folder that has moved shouldn't stop the session; Settings shows what is wrong.
        let read_before = history.iter().flat_map(|m| m.pages.clone()).collect();
        reading = Reading::new(material(app).unwrap_or(None), files.clone(), read_before);
        tools = reading.close_tools(eye.is_some());
        now_known.push(reading.context());
    }
    if let Some(lesson) = &lesson {
        tools.extend(lesson::tools());
        now_known.push(lesson.context());
    }
    if codes {
        // Exercises are the helper's job.
        tools.extend(Workshop::tools().into_iter().filter(|t| t["function"]["name"] != "set_exercise"));
        if lesson.is_some() || workshop.exercise.is_some() {
            now_known.push(workshop.context());
        }
    }
    if let Some(examiner) = &examiner {
        tools.extend(Examiner::tools());
        now_known.push(examiner.context());
    }
    if let (Some(path), Some(text)) = (&note, &note_text) {
        now_known.push(notes::context(path, text));
    }
    let last_visual = history.iter().rev().find_map(|m| m.visuals.last().cloned());
    let last_title = last_visual.as_ref().map(|v| v.title.clone());
    let library = library(app);
    let mut easel = Easel::new(last_visual, |visual: &Visual| {
        let (tell, hear) = mpsc::channel();
        app.trials.lock().unwrap().insert(visual.id, tell);
        let trial = updates.send(Update::Try { visual: visual.clone() }).ok().and_then(|_| hear.recv_timeout(TRIAL).ok());
        app.trials.lock().unwrap().remove(&visual.id);
        trial
    });
    // Lessons, exams and reviews need tools anyway. Chats go on without them.
    if can_use_tools || !tools.is_empty() {
        let mut kinds = vec![Kind::Visual];
        if !library.is_empty() {
            kinds.push(Kind::Research);
        }
        if codes {
            kinds.push(Kind::Exercise);
        }
        tools.extend(helper::tools(&kinds));
        rules = format!("{rules}\n\n{}", helper::RULES);
        if let Some(last) = &last_title {
            now_known.push(format!("The last visual the student has: \"{last}\"."));
        }
        now_known.push(helper::context(&history));
    }
    now_known.retain(|part| !part.is_empty());
    history.last_mut().expect("checked above").context = now_known.join("\n\n");
    let _ = updates.send(Update::Started { session, messages: show(app, &history)? });

    let mut drawn: Option<Instant> = None;
    let has_tools = !tools.is_empty();
    let list = tools.into();
    let mut jobs: Vec<Job> = Vec::new();
    let mut run = |name: &str, arguments: &str| {
        let secret = examiner.as_ref().is_some_and(|e| !e.state().finished);
        if name == "delegate" {
            let order: Order = match read_arguments(arguments) {
                Ok(order) => order,
                Err(e) => return format!("Not done: {e}").into(),
            };
            let by = roles.helper.clone().filter(|_| !order.yourself).unwrap_or_else(|| choice.clone());
            let desk = Desk { app, by, secret, cancel, updates };
            let (job, result) = desk.work(order, eye.as_ref(), &library, &mut easel, codes.then_some(&mut workshop));
            jobs.push(job);
            return result;
        }
        if let Some(mut result) = reading.run(name, arguments) {
            // The tutor may not see, or leave it to a model that costs less.
            if let Some(by) = roles.vision.clone().filter(|_| !result.images.is_empty()) {
                let desk = Desk { app, by, secret, cancel, updates };
                let (job, seen) = desk.look(std::mem::take(&mut result.images));
                jobs.push(job);
                return seen;
            }
            return result;
        }
        match (&mut examiner, &mut lesson) {
            (Some(examiner), _) => examiner.run(name, arguments),
            (None, Some(lesson)) => workshop.run(name, arguments).unwrap_or_else(|| lesson.run(name, arguments)),
            (None, None) => codes.then(|| workshop.run(name, arguments)).flatten().unwrap_or_else(|| format!("There is no tool called {name}").into()),
        }
    };
    let tools = has_tools.then_some(Tools { list: &list, run: &mut run });
    let reply = app.clients[&provider]
        .chat(key, &model, effort.as_deref(), &rules, &history, tools, cancel, |so_far| {
            if drawn.map_or(true, |at| at.elapsed() >= REDRAW) {
                drawn = Some(Instant::now());
                let _ = updates.send(Update::Text { html: render(so_far, Mode::Streaming) });
            }
        })
        .await;

    let mut said = reply.text;
    if said.is_empty() {
        // What the helper did was paid for, and may be useful. An exam instead must ask again
        // what the student hasn't seen.
        if jobs.is_empty() || examiner.is_some() {
            return Ok(Outcome { messages: show(app, &history)?, error: reply.incomplete });
        }
        said = "*(No reply yet, only the helper's work.)*".into();
    }
    let mut message = Message::new(Some(last), Role::Assistant, said);
    message.provider = Some(provider);
    message.model = Some(model);
    message.effort = effort;
    message.usage = reply.usage;
    message.incomplete = reply.incomplete;
    if let Some(lesson) = &lesson {
        message.lesson = Some(lesson.topic.clone());
        message.records = lesson.records.clone();
        message.concept = lesson.concept.clone();
        message.plan = lesson.plan.clone();
    }
    if let Some(examiner) = &mut examiner {
        message.exam = Some(examiner.state());
        message.records = examiner.lesson.records.clone();
        workshop = std::mem::take(&mut examiner.workshop);
    }
    if workshop.new {
        message.exercise = workshop.exercise;
    }
    message.visuals = easel.made;
    message.roles = Some(roles);
    message.jobs = jobs;
    message.note = note;
    message.files = files;
    message.pages = reading.pages.clone();
    app.store.append(session, &message).map_err(|e| format!("The reply could not be saved: {e}"))?;
    take_back(app, replaced)?;
    if let Some(lesson) = lesson.as_ref().or(examiner.as_ref().map(|e| &e.lesson)) {
        app.events.append(lesson.added(), learner::now()).map_err(|e| format!("The learner memory could not be saved: {e}"))?;
    }
    history.push(message);
    Ok(Outcome { messages: show(app, &history)?, error: None })
}

/// Where the helper does its jobs for one reply, with the student told all along.
struct Desk<'a> {
    app: &'a App,
    /// The model that does it.
    by: Settings,
    /// An exam is going on, so what the job is about isn't shown.
    secret: bool,
    cancel: &'a CancellationToken,
    updates: &'a Channel<Update>,
}

impl Desk<'_> {
    async fn worker(&self, choice: &Settings) -> Result<Worker<'_>, String> {
        let key = api_key(self.app, choice.provider).await?.ok_or_else(|| missing(choice.provider, "or choose another model for this"))?;
        Ok(Worker { client: &self.app.clients[&choice.provider], key, choice: choice.clone() })
    }

    fn tell(&self, job: Kind, title: &str, step: &str) {
        let (title, step) = if self.secret { (PREPARING, "Preparing") } else { (title, step) };
        let _ = self.updates.send(Update::Working { job, title: title.into(), model: self.by.model.clone(), step: step.into() });
    }

    fn finish(&self, kind: Kind, title: String, since: Instant, done: helper::Done) -> Job {
        let failed = done.result.is_err();
        let report = done.result.unwrap_or_else(|e| e);
        let job = Job {
            kind, title, report, failed, by: self.by.clone(), usage: done.usage, sight: done.sight,
            seconds: since.elapsed().as_secs(), pages: done.opened.pages, files: done.opened.files,
        };
        let _ = self.updates.send(Update::Worked { job: show_job(&job, self.secret) });
        job
    }

    /// Does a job, and says what to tell the tutor.
    fn work(&self, order: Order, eye: Option<&Settings>, library: &Library, easel: &mut Easel, workshop: Option<&mut Workshop>) -> (Job, ToolResult) {
        let since = Instant::now();
        let Order { job: kind, title, brief, .. } = order;
        let title = if title.trim().is_empty() { "Your question".into() } else { title.trim().chars().take(80).collect::<String>() };
        self.tell(kind, &title, "Starting");
        let failed = |e: String| helper::Done { result: Err(e), usage: None, sight: None, opened: Default::default() };
        let mut set = String::new();
        let mut done = helper::wait(async {
            let worker = match self.worker(&self.by).await {
                Ok(worker) => worker,
                Err(e) => return failed(e),
            };
            match (kind, workshop) {
                (Kind::Research, _) if !library.is_empty() => {
                    let eye = match eye {
                        // Without its key, the rest of the search can still be done.
                        Some(choice) => self.worker(choice).await.ok(),
                        None => None,
                    };
                    helper::research(&worker, eye.as_ref(), library, &brief, self.cancel, &mut |step| self.tell(kind, &title, step)).await
                }
                (Kind::Visual, _) => {
                    let before = easel.made.len();
                    easel.start_again();
                    let rules = easel.context();
                    self.tell(kind, &title, "Drawing it");
                    let mut run = |name: &str, arguments: &str| {
                        self.tell(kind, &title, "Trying it out");
                        let result = easel.run(name, arguments).unwrap_or_else(|| format!("There is no tool called {name}").into());
                        self.tell(kind, &title, if result.text.starts_with("Not shown") { "Fixing it" } else { "Finishing" });
                        result
                    };
                    let mut done = helper::make(&worker, &rules, &brief, Easel::tools(), &mut run, self.cancel).await;
                    done.result = made(done.result, easel.made.len() > before, "Shown.");
                    done
                }
                (Kind::Exercise, Some(workshop)) => {
                    self.tell(kind, &title, "Writing it");
                    let before = workshop.exercise.as_ref().map(|e| e.id);
                    let mut run = |name: &str, arguments: &str| {
                        self.tell(kind, &title, if name == "set_exercise" { "Running the solution on the tests" } else { "Checking a result" });
                        let result = workshop.run(name, arguments).unwrap_or_else(|| format!("There is no tool called {name}").into());
                        self.tell(kind, &title, if result.text.starts_with("Not done") { "Fixing it" } else { "Finishing" });
                        result
                    };
                    let mut done = helper::make(&worker, helper::EXERCISE, &brief, Workshop::tools(), &mut run, self.cancel).await;
                    let new = workshop.exercise.as_ref().filter(|e| Some(e.id) != before);
                    done.result = made(done.result, new.is_some(), "Set.");
                    if let Some(e) = new {
                        set = format!("\n\nThe editor starts with:\n{}\n\n{}", e.starter, workshop.context());
                    }
                    done
                }
                _ => failed("this can't be done here".into()),
            }
        });
        if self.cancel.is_cancelled() {
            done.result = Err("Stopped".into());
        }
        let job = self.finish(kind, title, since, done);
        let result = match (job.failed, kind) {
            (true, _) => format!("The helper didn't manage: {}. Give it a better brief, do it `yourself`, or go on without.", job.report.trim_end_matches('.')),
            (_, Kind::Visual) => format!("It is shown in the panel. In your reply, say in a sentence what to look at or try. The helper says:\n\n{}", job.report),
            (_, Kind::Exercise) => format!("The editor will open below your reply. Describe the task there, without the solution. The helper says:\n\n{}{set}", job.report),
            _ => job.report.clone(),
        };
        (job, result.into())
    }

    /// Has the vision model look at pages for the tutor.
    fn look(&self, pictures: Vec<String>) -> (Job, ToolResult) {
        const QUESTION: &str = "For each page in order: its text, with the formulas in LaTeX, and what its figures show, with their labels and values.";
        let since = Instant::now();
        let title = if pictures.len() == 1 { "A page".to_string() } else { format!("{} pages", pictures.len()) };
        self.tell(Kind::Look, &title, "Looking");
        let (result, usage) = helper::wait(async {
            match self.worker(&self.by).await {
                Ok(eye) => helper::look(&eye, pictures, QUESTION, self.cancel).await,
                Err(e) => (Err(e), None),
            }
        });
        let job = self.finish(Kind::Look, title, since, helper::Done { result, usage, sight: None, opened: Default::default() });
        let result = if job.failed { format!("Not done: {}", job.report) } else { job.report.clone() };
        (job, result.into())
    }
}

/// What counts is whether the thing is there, not what the helper says of it.
fn made(said: Result<String, String>, there: bool, otherwise: &str) -> Result<String, String> {
    match (there, said) {
        (true, said) => Ok(said.unwrap_or_else(|_| otherwise.into())),
        (false, Ok(said)) => Err(format!("it made nothing, and said: {said}")),
        (false, Err(e)) => Err(e),
    }
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .register_uri_scheme_protocol(visual::SCHEME, |_, _| {
            let page = tauri::http::Response::builder().header("content-type", "text/html; charset=utf-8").header("content-security-policy", visual::FRAME_POLICY);
            page.body(visual::FRAME.as_bytes()).expect("a valid answer")
        })
        .setup(|app| {
            #[cfg(windows)]
            app.handle().plugin(tauri_plugin_updater::Builder::new().build())?;
            let (data, local, cache) = match debug_var("BID_DATA_DIR") {
                Some(dir) => (PathBuf::from(&dir).join("data"), PathBuf::from(&dir).join("local"), PathBuf::from(dir).join("cache")),
                None => (app.path().app_data_dir()?.join("data"), app.path().app_config_dir()?, app.path().app_cache_dir()?.join("pages")),
            };
            let mut clients = HashMap::new();
            // Folders of replies cut off when the app was closed.
            let agy = cache.with_file_name("antigravity");
            let claude = cache.with_file_name("claude-code");
            let _ = std::fs::remove_dir_all(&agy);
            let _ = std::fs::remove_dir_all(&claude);
            for provider in Provider::ALL {
                let base = match provider {
                    Provider::Antigravity => agy.to_string_lossy().into_owned(),
                    Provider::ClaudeCode => claude.to_string_lossy().into_owned(),
                    _ => debug_var("BID_BASE_URL").unwrap_or_else(|| provider.base_url().into()),
                };
                clients.insert(provider, Client::new(provider, base)?);
            }
            let device = config::device_id(&local)?;
            app.manage(App {
                store: Store::new(&data, device.clone()),
                events: Events::new(&data, device.clone()),
                clients,
                sync: Sync::new(&data),
                settings: Mutex::new(Defaults::load(&data)?),
                running: Mutex::default(),
                trials: Mutex::default(),
                pairing: Mutex::default(),
                dictation: Mutex::default(),
                pictures: Mutex::default(),
                chatgpt: Default::default(),
                signing_in: Mutex::default(),
                searched: Mutex::default(),
                device,
                data,
                local,
                cache,
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            start, sync_now, check_update, install_update, set_repository, current_choice, sessions, open_session, rename_session, search_sessions, export_session, delete_session, fonts, models, set_choice, set_key, voice_key, set_voice_key, start_recording, finish_recording, cancel_recording, sign_in, cancel_sign_in, sign_out, set_antigravity, set_claude_code, open_link, stop, send, run_code, visual_tried, save_visual, networks, pair, seek_devices, unpair, read_handwriting, preview,
            knowledge, sheet, correct, undo, import_learning, lesson_map, concept_starts, folders, choose_folder, remove_folder, find_files, page_picture
        ])
        .run(tauri::generate_context!())
        .expect("the window could not be opened");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_are_added_changed_and_never_twice() {
        let mut all = Vec::new();
        put_folder(&mut all, "/a".into(), None).unwrap();
        put_folder(&mut all, "/b".into(), None).unwrap();
        assert!(put_folder(&mut all, "/a".into(), None).is_err());
        assert!(put_folder(&mut all, "/b".into(), Some(Path::new("/a"))).is_err());
        put_folder(&mut all, "/a".into(), Some(Path::new("/a"))).unwrap();
        put_folder(&mut all, "/c".into(), Some(Path::new("/a"))).unwrap();
        assert_eq!(all, [PathBuf::from("/c"), PathBuf::from("/b")]);
        let home = Some(Path::new("/home/me"));
        assert!(holds_everything(Path::new("/"), home) && holds_everything(Path::new("/home"), home) && holds_everything(Path::new("/home/me"), home));
        assert!(!holds_everything(Path::new("/home/me/papers"), home));
    }

    #[test]
    fn an_exam_does_not_say_what_the_helper_did() {
        let by = Settings { provider: Provider::OpenRouter, model: "m".into(), effort: None };
        let page = PageRef { file: "a.pdf".into(), page: 1 };
        let mut job = Job { kind: Kind::Research, title: "The ANSWER".into(), report: "ANSWER".into(), failed: false, by, usage: None, sight: None, seconds: 1, pages: vec![page], files: vec!["ANSWER.md".into()] };
        let shown = |job: &Job, secret| serde_json::to_string(&show_job(job, secret)).unwrap();
        assert!(shown(&job, false).contains("ANSWER") && !shown(&job, true).contains("ANSWER") && !shown(&job, true).contains("a.pdf"));
        // What a visual's maker says isn't for the student, unless it is why there is none.
        job.kind = Kind::Visual;
        assert!(show_job(&job, false).html.is_empty());
        job.failed = true;
        assert!(show_job(&job, false).html.contains("ANSWER") && !shown(&job, true).contains("ANSWER"));
    }

    #[test]
    fn what_counts_is_what_was_made() {
        assert_eq!(made(Err("cut off".into()), true, "Shown."), Ok("Shown.".into()));
        assert_eq!(made(Ok("It shows x".into()), true, "Shown."), Ok("It shows x".into()));
        assert!(made(Ok("Done!".into()), false, "Shown.").is_err());
        assert_eq!(made(Err("no key".into()), false, "Shown."), Err("no key".into()));
    }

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
