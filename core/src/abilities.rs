//! What the tutor is told about the app itself: what it offers, and which of it this student
//! can use now and has used before.

use crate::learner::day;
use serde::Deserialize;

/// What the app offers, added to the tutor's rules.
pub const APP: &str = include_str!("app.md");

/// How often something was used on this computer, and when it last was.
#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Used {
    pub times: u64,
    /// Milliseconds since 1970.
    pub last: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Device {
    #[default]
    None,
    /// It sends its pages to this chat.
    Here,
    /// It sends them to another chat.
    Elsewhere,
}

/// What only the window knows.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Ways {
    pub device: Device,
    pub pen: Used,
    pub photo: Used,
    pub dictation: Used,
    /// What some shortcuts do, and their keys as they are now.
    pub keys: Vec<(String, String)>,
}

/// What is set up on this computer.
#[derive(Clone, Copy, Debug, Default)]
pub struct Ready {
    /// A model can read handwriting.
    pub sight: bool,
    pub dictation: bool,
    /// The model can use tools, which visuals need.
    pub tools: bool,
    pub course: bool,
    pub notes: bool,
}

pub fn context(ready: Ready, ways: &Ways) -> String {
    let mut out = vec!["What the student can use in the app now:".to_string()];
    let mut say = |line: String| out.push(format!("- {line}"));
    say(match (ready.sight, ways.device) {
        (false, _) => "Handwriting and photos: no model here can read them. It needs a vision model, chosen in the bar below the chat.",
        (true, Device::Here) => "Handwriting and photos: ready, with a device connected to this chat now.",
        (true, Device::Elsewhere) => "Handwriting and photos: ready, but the device is connected to another chat. Pressing Handwriting here offers to move it.",
        (true, Device::None) => "Handwriting and photos: ready, no device connected now.",
    }.into());
    say(if ready.dictation { "Dictation: ready." } else { "Dictation: not set up. It needs a Deepgram key, in Settings, Providers." }.into());
    if !ready.tools {
        say("Visuals and coding exercises: this chat's model can't make them. It needs one that can use tools.".into());
    }
    say(if ready.course { "Course folder: chosen." } else { "Course folder: none. It can be chosen in Settings, Folders." }.into());
    say(if ready.notes { "Notes folder: chosen, so notes can be reviewed." } else { "Notes folder: none, so notes can't be reviewed until one is chosen in Settings, Folders." }.into());
    let used = |name: &str, used: Used| match used.times {
        0 => format!("{name} never"),
        1 => format!("{name} once, on {}", day(used.last)),
        n => format!("{name} {n} times, last on {}", day(used.last)),
    };
    say(format!("Used so far on this computer: {}.", [used("the tablet's pen", ways.pen), used("photos", ways.photo), used("dictation", ways.dictation)].join("; ")));
    if !ways.keys.is_empty() {
        say(format!("Shortcuts: {}.", ways.keys.iter().map(|(what, keys)| format!("{what} {keys}")).collect::<Vec<_>>().join("; ")));
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_what_is_ready_and_what_was_used() {
        let ways: Ways = serde_json::from_str(r#"{"device":"here","pen":{"times":3,"last":1798588800000},"keys":[["Handwriting","Ctrl+Shift+H"]]}"#).unwrap();
        let text = context(Ready { sight: true, dictation: false, tools: true, course: true, notes: false }, &ways);
        assert!(text.contains("connected to this chat"), "{text}");
        assert!(text.contains(&format!("the tablet's pen 3 times, last on {}", day(1798588800000))) && text.contains("photos never"), "{text}");
        assert!(text.contains("Dictation: not set up") && text.contains("Handwriting Ctrl+Shift+H") && !text.contains("Visuals"), "{text}");
        // Without a model that sees, a connected tablet is of no use.
        let blind = context(Ready::default(), &ways);
        assert!(blind.contains("no model here can read them") && !blind.contains("connected to this chat") && blind.contains("Visuals"), "{blind}");
    }

    #[test]
    fn a_window_that_says_nothing_is_fine() {
        let ways: Ways = serde_json::from_str("{}").unwrap();
        assert!(!context(Ready::default(), &ways).contains("Shortcuts"));
    }
}
