#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use bid_core::{
    antigravity,
    chatgpt::{self, Access, Account},
    coding::{self, Exercise, Report, Workshop},
    companion::{self, Network, News, Pairing},
    config::{self, Place, Settings},
    exam::{Exam, Examiner, Progress},
    export,
    finder,
    handwriting::{self, Reading as Handwriting},
    import,
    learner::{self, Entry, Event, Events, Level, Source, Topic},
    lesson::{self, Lesson},
    material::{Material, PageRef, Reading},
    notes::{self, Vault},
    provider::{Client, Model, Provider, Tools},
    render::{is_safe_url, render, Mode},
    session::{self, Hit, Message, Recorded, Role, Store, Summary, Usage},
    sync::Sync,
    visual::{self, Easel, Trial, Visual},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashMap},
    fmt::Display,
    path::PathBuf,
    sync::{mpsc, Mutex},
    time::{Duration, Instant},
};
use tauri::{ipc::Channel, AppHandle, Emitter, Manager, State};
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
    settings: Mutex<Settings>,
    running: Mutex<HashMap<Uuid, CancellationToken>>,
    /// Visuals being tried out in the window.
    trials: Mutex<HashMap<Uuid, mpsc::Sender<Trial>>>,
    /// Open while a tablet can send pages.
    pairing: Mutex<Option<Pairing>>,
    /// The handwriting behind each message, until the app closes.
    pictures: Mutex<HashMap<Uuid, Vec<String>>>,
    /// The ChatGPT access token. Holding the lock also keeps two refreshes from running.
    chatgpt: tokio::sync::Mutex<Option<Access>>,
    /// Set while the browser is signing in.
    signing_in: Mutex<Option<CancellationToken>>,
    /// Names this computer to OpenAI.
    device: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Start {
    sessions: Vec<Summary>,
    choice: Settings,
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
}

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
    tauri::async_runtime::spawn_blocking(move || {
        keyring::Entry::new("break-it-down", &provider.name().to_lowercase()).and_then(action).map_err(|e| format!("System keyring: {e}"))
    })
    .await
    .map_err(text)?
}

async fn saved_key(provider: Provider) -> Result<Option<String>, String> {
    if let Some(key) = debug_var("BID_API_KEY") {
        return Ok(Some(key));
    }
    keyring(provider, |entry| match entry.get_password() {
        Ok(key) => Ok(Some(key)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(e),
    })
    .await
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
    if provider == Provider::Antigravity {
        let setup = antigravity::Setup::load(&app.local).map_err(text)?;
        if !setup.enabled {
            return Ok(None);
        }
        let program = setup.program().ok_or("The `agy` program was not found. Give its path in Settings.")?;
        return Ok(Some(program.to_string_lossy().into_owned()));
    }
    let from_environment = environment_key(provider).map(|(_, key)| key);
    match saved_key(provider).await {
        Ok(saved) => Ok(saved.or(from_environment)),
        Err(e) => from_environment.map(Some).ok_or(e),
    }
}

async fn key_state(app: &App, provider: Provider) -> KeyState {
    // For Antigravity, `saved` says it is on and `account` where its program is.
    if provider == Provider::Antigravity {
        let (setup, error) = match antigravity::Setup::load(&app.local) {
            Ok(setup) => (setup, None),
            Err(e) => (Default::default(), Some(e.to_string())),
        };
        let program = setup.program().map(|p| p.to_string_lossy().into_owned());
        let error = error.or_else(|| (setup.enabled && program.is_none()).then(|| "The program was not found. Give its path.".into()));
        let account = program.or_else(|| Some(setup.path.clone()).filter(|p| !p.is_empty()));
        return KeyState { provider, name: provider.name(), saved: setup.enabled, variable: None, error, account };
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
fn current_choice(app: State<'_, App>) -> Settings {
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
async fn set_choice(handle: AppHandle, app: State<'_, App>, choice: Settings) -> Result<(), String> {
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
    let key = key.trim().to_string();
    keyring(provider, move |entry| {
        if key.is_empty() {
            return match entry.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(e) => Err(e),
            };
        }
        entry.set_password(&key)
    })
    .await?;
    Ok(key_state(&app, provider).await)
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
}

/// The map of a lesson's topic, once it has one.
#[tauri::command]
async fn lesson_map(app: State<'_, App>, session: Uuid) -> Result<Option<LessonMap>, String> {
    let messages = app.store.load(session).map_err(text)?;
    let Some(last) = messages.last() else { return Ok(None) };
    let topics = learner::state(&app.events.load().map_err(text)?, learner::now());
    let Some(mut topic) = topics.into_iter().find(|t| Some(&t.id) == last.lesson.as_ref()) else { return Ok(None) };
    let current = lesson::current(&topic, named(&messages).as_deref()).map(|c| c.id.clone());
    present(&mut topic);
    Ok(Some(LessonMap { topic, current }))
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

/// None when no folder is chosen.
fn material(app: &App) -> Result<Option<Material>, String> {
    let Some(folder) = Place::Course.folder(&app.local).map_err(text)? else { return Ok(None) };
    Material::open(&folder, app.cache.clone()).map(Some).map_err(|e| format!("{}: {e}", folder.display()))
}

fn vault(app: &App) -> Result<Option<Vault>, String> {
    let Some(folder) = Place::Vault.folder(&app.local).map_err(text)? else { return Ok(None) };
    Vault::open(&folder).map(Some).map_err(|e| format!("{}: {e}", folder.display()))
}

#[tauri::command]
async fn folder_state(app: State<'_, App>, place: Place) -> Result<FolderState, String> {
    let folder = place.folder(&app.local).map_err(text)?.unwrap_or_default().display().to_string();
    let count = match place {
        Place::Course => material(&app).and_then(|m| m.map_or(Ok(0), |m| Ok(m.files("")?.len()))),
        Place::Vault => vault(&app).and_then(|v| v.map_or(Ok(0), |v| Ok(v.list()?.len()))),
    };
    Ok(match count {
        Ok(files) => FolderState { folder, files, error: None },
        Err(e) => FolderState { folder, files: 0, error: Some(e) },
    })
}

/// The course files or notes that match, best first, or None when no folder is chosen.
#[tauri::command]
async fn find_files(app: State<'_, App>, place: Place, query: String) -> Result<Option<Vec<String>>, String> {
    let all = match place {
        Place::Course => material(&app)?.map(|m| m.files("")).transpose()?,
        Place::Vault => vault(&app)?.map(|v| v.list()).transpose()?,
    };
    Ok(all.map(|paths| finder::find(&query, paths, 200)))
}

#[tauri::command]
async fn set_folder(handle: AppHandle, app: State<'_, App>, place: Place, folder: String) -> Result<FolderState, String> {
    let folder = expand(&handle, &folder)?;
    if !folder.as_os_str().is_empty() && !folder.is_dir() {
        return Err(format!("{} is not a folder", folder.display()));
    }
    place.choose(&app.local, folder).map_err(text)?;
    folder_state(app, place).await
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
    let pairing = companion::pair(&app.local, network.address, companion::PORT, move |news: News| {
        let _ = handle.emit("companion", news);
    })
    .await?;
    let paired = Paired { link: pairing.link.clone(), code: pairing.code.clone() };
    *app.pairing.lock().unwrap() = Some(pairing);
    Ok(paired)
}

#[tauri::command]
fn unpair(app: State<'_, App>) {
    app.pairing.lock().unwrap().take();
}

/// Reads a handwritten page. The student checks the text before it is sent.
#[tauri::command]
async fn read_handwriting(app: State<'_, App>, choice: Settings, picture: String) -> Result<Handwriting, String> {
    let Settings { provider, model, effort } = choice;
    let key = api_key(&app, provider).await?.ok_or_else(|| missing(provider, "or choose another model"))?;
    handwriting::read(&app.clients[&provider], &key, &model, effort.as_deref(), picture).await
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
}

#[tauri::command]
async fn send(
    handle: AppHandle,
    app: State<'_, App>,
    session: Option<Uuid>,
    choice: Settings,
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
    let result = reply(&app, &key, choice, session, new, ask, &cancel, &updates).await;
    app.running.lock().unwrap().remove(&session);
    sync_now(handle);
    result
}

async fn reply(
    app: &App,
    key: &str,
    Settings { provider, model, effort }: Settings,
    session: Uuid,
    new: bool,
    Ask { message, edit, code, lesson, note, exam, files, vision, tools: can_use_tools, pictures, usage }: Ask,
    cancel: &CancellationToken,
    updates: &Channel<Update>,
) -> Result<Outcome, String> {
    let mut rules = config::tutor_rules(&app.data).map_err(text)?;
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
        rules = format!("{rules}\n\n{}", handwriting::CONTEXT);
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
    }
    rules = format!("{rules}\n\nToday is {}.\n\n{known}", learner::day(now));
    let mut tools = Vec::new();
    let mut reading = Reading::default();
    if lesson.is_some() || examiner.is_some() || note.is_some() {
        // A folder that has moved shouldn't stop the session; Settings shows what is wrong.
        let read_before = history.iter().flat_map(|m| m.pages.clone()).collect();
        reading = Reading::new(material(app).unwrap_or(None), files.clone(), read_before);
        tools = reading.tools(vision);
        rules = format!("{rules}\n\n{}", reading.context());
    }
    if let Some(lesson) = &lesson {
        tools.extend(lesson::tools());
        tools.extend(Workshop::tools());
        rules = format!("{rules}\n\n{}\n\n{}", lesson.context(), workshop.context());
    }
    if let Some(examiner) = &examiner {
        tools.extend(Examiner::tools());
        rules = format!("{rules}\n\n{}", examiner.context());
    }
    if let (Some(path), Some(text)) = (&note, &note_text) {
        rules = format!("{rules}\n\n{}", notes::context(path, text));
    }
    let last_visual = history.iter().rev().find_map(|m| m.visuals.last().cloned());
    let mut easel = Easel::new(last_visual, |visual: &Visual| {
        let (tell, hear) = mpsc::channel();
        app.trials.lock().unwrap().insert(visual.id, tell);
        let trial = updates.send(Update::Try { visual: visual.clone() }).ok().and_then(|_| hear.recv_timeout(TRIAL).ok());
        app.trials.lock().unwrap().remove(&visual.id);
        trial
    });
    // Lessons, exams and reviews need tools anyway. Chats go on without them.
    if can_use_tools || !tools.is_empty() {
        tools.extend(Easel::tools());
        rules = format!("{rules}\n\n{}", easel.context());
    }
    let _ = updates.send(Update::Started { session, messages: show(app, &history)? });

    let mut drawn: Option<Instant> = None;
    let has_tools = !tools.is_empty();
    let list = tools.into();
    let mut run = |name: &str, arguments: &str| {
        if let Some(result) = reading.run(name, arguments).or_else(|| easel.run(name, arguments)) {
            return result;
        }
        match (&mut examiner, &mut lesson) {
            (Some(examiner), _) => examiner.run(name, arguments),
            (None, Some(lesson)) => workshop.run(name, arguments).unwrap_or_else(|| lesson.run(name, arguments)),
            (None, None) => format!("There is no tool called {name}").into(),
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

    if reply.text.is_empty() {
        return Ok(Outcome { messages: show(app, &history)?, error: reply.incomplete });
    }
    let mut message = Message::new(Some(last), Role::Assistant, reply.text);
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

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .register_uri_scheme_protocol(visual::SCHEME, |_, _| {
            let page = tauri::http::Response::builder().header("content-type", "text/html; charset=utf-8").header("content-security-policy", visual::FRAME_POLICY);
            page.body(visual::FRAME.as_bytes()).expect("a valid answer")
        })
        .setup(|app| {
            let (data, local, cache) = match debug_var("BID_DATA_DIR") {
                Some(dir) => (PathBuf::from(&dir).join("data"), PathBuf::from(&dir).join("local"), PathBuf::from(dir).join("cache")),
                None => (app.path().app_data_dir()?.join("data"), app.path().app_config_dir()?, app.path().app_cache_dir()?.join("pages")),
            };
            let mut clients = HashMap::new();
            // Folders of replies cut off when the app was closed.
            let agy = cache.with_file_name("antigravity");
            let _ = std::fs::remove_dir_all(&agy);
            for provider in Provider::ALL {
                let base = match provider {
                    Provider::Antigravity => agy.to_string_lossy().into_owned(),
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
                settings: Mutex::new(Settings::load(&data)?),
                running: Mutex::default(),
                trials: Mutex::default(),
                pairing: Mutex::default(),
                pictures: Mutex::default(),
                chatgpt: Default::default(),
                signing_in: Mutex::default(),
                device,
                data,
                local,
                cache,
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            start, sync_now, set_repository, current_choice, sessions, open_session, rename_session, search_sessions, export_session, delete_session, fonts, models, set_choice, set_key, sign_in, cancel_sign_in, sign_out, set_antigravity, open_link, stop, send, run_code, visual_tried, save_visual, networks, pair, unpair, read_handwriting, preview,
            knowledge, sheet, correct, undo, import_learning, lesson_map, folder_state, set_folder, find_files, page_picture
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
