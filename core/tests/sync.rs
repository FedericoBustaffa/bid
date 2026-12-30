//! Several devices sharing one repository on disk.

use bid_core::{config::{tutor_rules, Defaults, Settings}, session::{Message, Role, Store}, sync::Sync};
use std::{fs, path::{Path, PathBuf}, process::Command};
use tempfile::TempDir;
use uuid::Uuid;

struct Device {
    data: PathBuf,
    store: Store,
    sync: Sync,
}

fn device(root: &TempDir, name: &str) -> Device {
    let data = root.path().join(name);
    Device { store: Store::new(&data, name.into()), sync: Sync::new(&data), data }
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").current_dir(dir).args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args).output().unwrap();
    assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().into()
}

fn setup() -> (TempDir, String) {
    let root = tempfile::tempdir().unwrap();
    git(root.path(), &["init", "-q", "--bare", "-b", "main", "remote.git"]);
    let url = root.path().join("remote.git").to_str().unwrap().to_string();
    (root, url)
}

fn say(device: &Device, session: Uuid, text: &str) {
    let parent = device.store.load(session).ok().and_then(|m| m.last().map(|m| m.id));
    device.store.append(session, &Message::new(parent, Role::User, text.into())).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(2));
}

fn texts(device: &Device, session: Uuid) -> Vec<String> {
    device.store.load(session).unwrap().into_iter().map(|m| m.text).collect()
}

fn model(device: &Device) -> String {
    Defaults::load(&device.data).unwrap().tutor.model
}

fn choose(device: &Device, model: &str) {
    Defaults { tutor: Settings { model: model.into(), ..Default::default() }, ..Default::default() }.save(&device.data).unwrap();
}

#[tokio::test]
async fn a_chat_goes_back_and_forth() {
    let (root, url) = setup();
    let (a, b) = (device(&root, "a"), device(&root, "b"));
    let chat = Uuid::now_v7();
    say(&a, chat, "one");
    a.sync.connect(&url).await.unwrap();
    b.sync.connect(&url).await.unwrap();
    say(&b, chat, "two");
    assert!(!b.sync.sync().await.unwrap());
    assert!(a.sync.sync().await.unwrap());
    assert_eq!(texts(&a, chat), ["one", "two"]);
    assert!(!a.sync.sync().await.unwrap(), "nothing new the second time");
}

#[tokio::test]
async fn work_done_offline_on_both_sides_is_all_kept() {
    let (root, url) = setup();
    let (a, b) = (device(&root, "a"), device(&root, "b"));
    let chat = Uuid::now_v7();
    say(&a, chat, "start");
    a.sync.connect(&url).await.unwrap();
    b.sync.connect(&url).await.unwrap();
    say(&a, chat, "from a");
    say(&b, chat, "from b");
    a.sync.sync().await.unwrap();
    b.sync.sync().await.unwrap();
    a.sync.sync().await.unwrap();
    assert_eq!(texts(&a, chat), ["start", "from b"]);
    assert_eq!(texts(&a, chat), texts(&b, chat));
    let mine = fs::read_to_string(b.data.join(format!("sessions/{chat}/a.jsonl"))).unwrap();
    assert!(mine.contains("from a"));
}

#[tokio::test]
async fn a_new_device_takes_the_shared_settings() {
    let (root, url) = setup();
    let (a, b) = (device(&root, "a"), device(&root, "b"));
    choose(&a, "a/model");
    fs::write(a.data.join("config/tutor.md"), "my own rules\n").unwrap();
    a.sync.connect(&url).await.unwrap();
    // The other device was already used on its own.
    choose(&b, "b/model");
    tutor_rules(&b.data).unwrap();
    let chat = Uuid::now_v7();
    say(&b, chat, "earlier work");
    b.sync.connect(&url).await.unwrap();
    assert_eq!(model(&b), "a/model");
    assert_eq!(tutor_rules(&b.data).unwrap(), "my own rules\n");
    a.sync.sync().await.unwrap();
    assert_eq!(texts(&a, chat), ["earlier work"]);
}

#[tokio::test]
async fn settings_changed_on_both_devices_never_block_sync() {
    let (root, url) = setup();
    let (a, b) = (device(&root, "a"), device(&root, "b"));
    choose(&a, "old");
    a.sync.connect(&url).await.unwrap();
    b.sync.connect(&url).await.unwrap();
    choose(&a, "from-a");
    choose(&b, "from-b");
    a.sync.sync().await.unwrap();
    b.sync.sync().await.unwrap();
    a.sync.sync().await.unwrap();
    assert_eq!((model(&a), model(&b)), ("from-b".into(), "from-b".into()));
}

#[tokio::test]
async fn devices_syncing_at_the_same_moment() {
    let (root, url) = setup();
    let devices: Vec<Device> = ["a", "b", "c"].iter().map(|n| device(&root, n)).collect();
    for d in &devices {
        d.sync.connect(&url).await.unwrap();
    }
    let chats: Vec<Uuid> = devices.iter().map(|d| { let id = Uuid::now_v7(); say(d, id, "x"); id }).collect();
    let (x, y, z) = tokio::join!(devices[0].sync.sync(), devices[1].sync.sync(), devices[2].sync.sync());
    (x.unwrap(), y.unwrap(), z.unwrap());
    for d in &devices {
        d.sync.sync().await.unwrap();
    }
    for d in &devices {
        assert_eq!(d.store.list().unwrap().len(), chats.len());
    }
}

#[tokio::test]
async fn only_shared_folders_leave_the_device() {
    let (root, url) = setup();
    let a = device(&root, "a");
    choose(&a, "m");
    fs::write(a.data.join("secret.txt"), "x").unwrap();
    fs::write(a.data.join("index.db"), "x").unwrap();
    fs::write(a.data.join("config/settings.tmp"), "x").unwrap();
    a.sync.connect(&url).await.unwrap();
    assert_eq!(git(&root.path().join("remote.git"), &["ls-tree", "-r", "--name-only", "main"]), "config/settings.json");
}

#[tokio::test]
async fn a_repository_used_for_something_else_is_refused() {
    let (root, url) = setup();
    let other = root.path().join("project");
    git(root.path(), &["clone", "-q", &url, "project"]);
    fs::write(other.join("main.rs"), "fn main() {}").unwrap();
    git(&other, &["add", "."]);
    git(&other, &["commit", "-qm", "x"]);
    git(&other, &["push", "-q", "origin", "HEAD:main"]);
    let a = device(&root, "a");
    choose(&a, "m");
    assert!(a.sync.connect(&url).await.unwrap_err().contains("other files"));
    assert_eq!(a.sync.remote().await.unwrap(), None);
    assert!(!a.data.join("main.rs").exists());
}

#[tokio::test]
async fn a_failed_connection_leaves_nothing_behind_and_can_be_retried() {
    let (root, url) = setup();
    let a = device(&root, "a");
    choose(&a, "m");
    assert!(a.sync.connect(root.path().join("nowhere.git").to_str().unwrap()).await.unwrap_err().contains("not found"));
    assert_eq!(a.sync.remote().await.unwrap(), None);
    for bad in ["--upload-pack=x", "ext::sh -c x", "bid-data"] {
        assert!(a.sync.connect(bad).await.is_err());
    }
    a.sync.connect(&url).await.unwrap();
    a.sync.disconnect().await.unwrap();
    assert!(!a.sync.sync().await.unwrap());
    assert_eq!(model(&a), "m");
}

#[tokio::test]
async fn an_unreachable_repository_loses_nothing() {
    let (root, url) = setup();
    let (a, b) = (device(&root, "a"), device(&root, "b"));
    a.sync.connect(&url).await.unwrap();
    let away = root.path().join("away.git");
    fs::rename(&url, &away).unwrap();
    let chat = Uuid::now_v7();
    say(&a, chat, "offline");
    assert!(a.sync.sync().await.is_err());
    fs::rename(&away, &url).unwrap();
    a.sync.sync().await.unwrap();
    b.sync.connect(&url).await.unwrap();
    assert_eq!(texts(&b, chat), ["offline"]);
}

#[tokio::test]
async fn a_chat_deleted_while_the_other_device_writes_in_it() {
    let (root, url) = setup();
    let (a, b) = (device(&root, "a"), device(&root, "b"));
    let chat = Uuid::now_v7();
    say(&a, chat, "SECRET one");
    a.sync.connect(&url).await.unwrap();
    b.sync.connect(&url).await.unwrap();
    say(&b, chat, "SECRET two");
    b.sync.sync().await.unwrap();
    a.sync.sync().await.unwrap();
    a.store.delete(chat).unwrap();
    say(&b, chat, "SECRET three"); // offline, not knowing
    for _ in 0..2 {
        for d in [&a, &b] {
            d.sync.sync().await.unwrap();
            d.store.clear_deleted().unwrap();
        }
    }
    a.sync.sync().await.unwrap();
    for d in [&a, &b] {
        assert!(d.store.list().unwrap().is_empty());
        for name in ["a", "b"] {
            assert!(!fs::read_to_string(d.data.join(format!("sessions/{chat}/{name}.jsonl"))).unwrap().contains("SECRET"));
        }
    }
}
