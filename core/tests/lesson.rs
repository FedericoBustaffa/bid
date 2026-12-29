//! A short lesson with a real model, to read and judge:
//! `PROVIDER=openrouter MODEL=... EFFORT=low cargo test -p bid-core --test lesson -- --ignored --nocapture`

use bid_core::{
    config::{DEFAULT_TUTOR, TEACH},
    learner,
    lesson::{self, Lesson},
    material::{Material, Reading},
    provider::{Client, Provider, Tools},
    session::{Message, Role},
};
use tokio_util::sync::CancellationToken;

const STUDENT: [&str; 6] = [
    "Teach me binary search, as a deep study for an algorithms exam. I have no material, use your own knowledge. I know arrays and loops well. Skip the probing and propose a plan with at most 4 concepts.",
    "The plan is fine, go.",
    "Because the array is sorted: if the middle value is smaller than the target, everything to its left is smaller too, so I can discard that whole half without looking at it.",
    "Each comparison halves what is left, so after k steps n/2^k elements remain, and it stops when that is 1: k = log2(n).",
    "It would still work on an unsorted array, just slower.",
    "Oh right: on [3, 1, 2] looking for 3, the middle is 1, I'd go right and miss it. The order is what makes discarding a half safe.",
];

#[tokio::test]
#[ignore = "uses a real key and costs a little"]
async fn a_real_lesson() {
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    let provider = Provider::ALL.into_iter().find(|p| p.name().eq_ignore_ascii_case(&var("PROVIDER"))).unwrap_or_default();
    let key = provider.key_variables().iter().find_map(|v| std::env::var(v).ok()).expect("a key in the environment");
    let client = Client::new(provider, std::env::var("BASE").unwrap_or(provider.base_url().into())).unwrap();
    let effort = Some(var("EFFORT")).filter(|e| !e.is_empty());
    let session = uuid::Uuid::now_v7();
    let (mut entries, mut topic, mut cost, mut history) = (Vec::new(), String::new(), 0.0, Vec::<Message>::new());
    let (mut concept, mut pages) = (None, Vec::new());
    let own = var("SAY");
    let script: Vec<&str> = if own.is_empty() { STUDENT.to_vec() } else { own.split('|').collect() };
    for said in script {
        println!("\n>>> {said}\n");
        history.push(Message::new(history.last().map(|m| m.id), Role::User, said.into()));
        let mut lesson = Lesson::new(session, topic.clone(), concept.take(), entries.clone());
        lesson.must_propose = true;
        lesson.proposed = lesson::proposed(&history);
        let course = std::env::var("COURSE_DIR").ok();
        let folder = std::env::temp_dir().join("bid-lesson-test");
        let mut reading = Reading::new(course.as_ref().map(|c| Material::open(c.as_ref(), folder).unwrap()), linked(), pages.clone());
        let rules = format!(
            "{DEFAULT_TUTOR}\n\n{TEACH}\n\nToday is {}.\n\n{}\n\n{}\n\n{}",
            learner::day(learner::now()), learner::summary(&learner::state(&entries, learner::now())), lesson.context(), reading.context()
        );
        let list = reading.tools(true);
        let mut run = |name: &str, arguments: &str| {
            let result = reading.run(name, arguments).unwrap_or_else(|| lesson.run(name, arguments));
            println!("[{name} {arguments}\n -> {}]", result.text.lines().next().unwrap_or_default());
            result
        };
        let list = [lesson::tools(), list].concat().into();
        let tools = Tools { list: &list, run: &mut run };
        let reply = client.chat(&key, &var("MODEL"), effort.as_deref(), &rules, &history, Some(tools), &CancellationToken::new(), |_| {}).await;
        println!("{}", reply.text);
        assert_eq!(reply.incomplete, None);
        cost += reply.usage.and_then(|u| u.cost).unwrap_or(0.0);
        entries.extend_from_slice(lesson.added());
        topic = lesson.topic.clone();
        concept = lesson.concept.clone();
        pages.extend(reading.pages.clone());
        let mut message = Message::new(history.last().map(|m| m.id), Role::Assistant, reply.text);
        message.plan = lesson.plan.clone();
        message.records = lesson.records.clone();
        history.push(message);
    }
    println!("\n=== {}\ncost ${cost:.4}", Lesson::new(session, topic.clone(), None, entries).context());
    assert!(!topic.is_empty(), "no plan was saved");
}

/// `FILES`, separated by commas, as if the student had linked them.
fn linked() -> Vec<String> {
    std::env::var("FILES").unwrap_or_default().split(',').filter(|f| !f.is_empty()).map(Into::into).collect()
}
