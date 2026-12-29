//! A whole exam with a real model, answered by another one, to read and judge:
//! `COURSE_DIR=... FILES=... PROVIDER=openrouter MODEL=... EFFORT=low cargo test -p bid-core --test exam -- --ignored --nocapture`

use bid_core::{
    config::{DEFAULT_TUTOR, PRACTICE},
    coding,
    exam::{Exam, Examiner},
    learner::Entry,
    lesson::Lesson,
    material::{Material, Reading},
    provider::{Client, Provider, Tools},
    session::{open_exercise, workshop, Message, Role},
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

const STUDENT: &str = "You are a student at an oral exam. Answer the professor's last question in one to four sentences, with your reasoning, \
    as someone who studied but not perfectly: about one answer in three has a mistake, which you fix after a hint. Don't ask questions.";
const TURNS: usize = 14;

#[tokio::test]
#[ignore = "uses a real key and costs a little"]
async fn a_real_exam() {
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    let provider = Provider::ALL.into_iter().find(|p| p.name().eq_ignore_ascii_case(&var("PROVIDER"))).unwrap_or_default();
    let key = provider.key_variables().iter().find_map(|v| std::env::var(v).ok()).expect("a key in the environment");
    let client = Client::new(provider, provider.base_url()).unwrap();
    let (effort, cancel) = (var("EFFORT"), CancellationToken::new());
    let files: Vec<String> = var("FILES").split(',').filter(|f| !f.is_empty()).map(Into::into).collect();
    let mut entries: Vec<Entry> = Vec::new();
    let (mut history, mut cost) = (Vec::<Message>::new(), 0.0);
    let mut said = if var("SAY").is_empty() { "Examine me on the linked slides. 2 questions, the last one about code.".into() } else { var("SAY") };
    let mut exam = Exam::default();
    let mut tried = false;
    for _ in 0..TURNS {
        let mut message = Message::new(history.last().map(|m| m.id), Role::User, said.clone());
        if let Some(exercise) = open_exercise(&history) {
            // First the empty starter, then the tutor's own solution.
            let solution = serde_json::to_value(&exercise).unwrap()["solution"].as_str().unwrap().to_string();
            let code = if tried { solution } else { exercise.starter.clone() };
            tried = true;
            let (attempt, _) = exercise.attempt(&code).unwrap();
            message.text = coding::message("", &code, &attempt, true);
            message.attempt = Some(attempt);
        }
        println!("\n>>> {}\n", message.text);
        message.exam = Some(exam.clone());
        history.push(message);

        let course = Material::open(var("COURSE_DIR").as_ref(), std::env::temp_dir().join("bid-lesson-test")).ok();
        let read = history.iter().flat_map(|m| m.pages.clone()).collect();
        let mut reading = Reading::new(course, files.clone(), read);
        let lesson = Lesson::new(Uuid::nil(), exam.topic.clone(), None, entries.clone());
        let mut examiner = Examiner::new(exam.clone(), lesson, workshop(&history));
        let list = [reading.tools(true), Examiner::tools()].concat().into();
        let rules = format!("{DEFAULT_TUTOR}\n\n{PRACTICE}\n\n{}\n\n{}", reading.context(), examiner.context());
        let mut run = |name: &str, arguments: &str| {
            let result = reading.run(name, arguments).unwrap_or_else(|| examiner.run(name, arguments));
            println!("[{name} {}\n -> {}]", arguments.chars().take(900).collect::<String>(), result.text.chars().take(200).collect::<String>().replace('\n', " / "));
            result
        };
        let tools = Tools { list: &list, run: &mut run };
        let reply = client.chat(&key, &var("MODEL"), Some(&effort), &rules, &history, Some(tools), &cancel, |_| {}).await;
        println!("\n{}", reply.text);
        assert_eq!(reply.incomplete, None);
        cost += reply.usage.and_then(|u| u.cost).unwrap_or(0.0);
        exam = examiner.state();
        entries.extend_from_slice(examiner.lesson.added());
        let mut message = Message::new(history.last().map(|m| m.id), Role::Assistant, reply.text);
        message.exam = Some(exam.clone());
        message.pages = reading.pages;
        message.exercise = examiner.workshop.exercise.filter(|_| examiner.workshop.new);
        tried &= message.exercise.is_none();
        history.push(message);
        if exam.finished {
            break;
        }
        // The same words, seen from the student's side.
        let mut turned = history.clone();
        turned.iter_mut().for_each(|m| m.role = if m.role == Role::User { Role::Assistant } else { Role::User });
        let answer = client.chat(&key, &var("STUDENT"), None, STUDENT, &turned[1..], None, &cancel, |_| {}).await;
        cost += answer.usage.and_then(|u| u.cost).unwrap_or(0.0);
        said = answer.text;
    }
    println!("\n=== finished: {}, cost ${cost:.4}", exam.finished);
}
