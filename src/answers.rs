//! Answers kept for the answer page: conversations of questions and answers with their
//! sources, searchable, saved as JSON and exported as Markdown.

use crate::ai::Message;
use crate::kiwix::{self, Passage};
use serde::{Deserialize, Serialize};

/// One question and its answer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Turn {
    pub question: String,
    pub answer: String,
    #[serde(default)]
    pub sources: Vec<Passage>,
    /// The model that answered.
    #[serde(default)]
    pub model: String,
    /// Read many sources, in the background.
    #[serde(default)]
    pub deep: bool,
    /// Whether the model answered without sources, from what it knows.
    #[serde(default)]
    pub unchecked: bool,
}

/// A question with its follow-ups.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Conversation {
    pub id: String,
    /// Seconds since 1970 when it started.
    pub started: u64,
    pub turns: Vec<Turn>,
}

impl Conversation {
    /// What it's listed as: its first question.
    pub fn title(&self) -> String {
        let first = self.turns.first().map(|t| t.question.trim()).unwrap_or_default();
        let line = first.lines().next().unwrap_or_default();
        if line.chars().count() > 80 {
            format!("{}…", line.chars().take(79).collect::<String>())
        } else {
            line.to_string()
        }
    }

    /// Whether every word of `query` is somewhere in it.
    pub fn matches(&self, query: &str) -> bool {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        if words.is_empty() {
            return true;
        }
        let text = self
            .turns
            .iter()
            .map(|t| format!("{}\n{}", t.question, t.answer))
            .collect::<Vec<_>>()
            .join("\n")
            .to_lowercase();
        words.iter().all(|w| text.contains(w.as_str()))
    }

    /// The conversation as Markdown: each question as a heading, the answer with its
    /// citations linked, and the sources under it.
    pub fn markdown(&self) -> String {
        let mut out = String::new();
        for (i, turn) in self.turns.iter().enumerate() {
            if i > 0 {
                out.push_str("\n\n");
            }
            out.push_str(&format!("## {}\n\n", turn.question.trim()));
            out.push_str(kiwix::link_citations(turn.answer.trim(), &turn.sources).trim());
            if !turn.sources.is_empty() {
                out.push_str("\n\nSources:\n");
                for (n, source) in turn.sources.iter().enumerate() {
                    let url = source.url.replace(' ', "%20").replace(')', "%29");
                    out.push_str(&format!("\n{}. [{}]({url}) · {}", n + 1, source.title, source.book));
                }
            } else if turn.unchecked {
                out.push_str("\n\n_From the model's own knowledge, unchecked._");
            }
        }
        out.push('\n');
        out
    }
}

/// The earlier turns as chat messages, so a follow-up knows what was said. Sources of earlier
/// turns stay out: the answers already carry what mattered.
pub fn history_messages(turns: &[Turn]) -> Vec<Message> {
    turns
        .iter()
        .flat_map(|t| {
            [
                Message { role: "user", content: t.question.trim().to_string() },
                Message { role: "assistant", content: t.answer.trim().to_string() },
            ]
        })
        .collect()
}

/// A follow-up's messages: the instruction (and the source rules when there are sources),
/// the conversation so far, then the new question with its sources.
pub fn follow_up_messages(
    instruction: &str,
    earlier: &[Turn],
    question: &str,
    passages: &[Passage],
    from_memory: bool,
) -> Vec<Message> {
    let mut messages = if passages.is_empty() {
        crate::ai::messages(instruction, question)
    } else {
        kiwix::grounded_messages(instruction, question, passages, from_memory)
    };
    let at = usize::from(messages.first().is_some_and(|m| m.role == "system"));
    let history = history_messages(earlier);
    messages.splice(at..at, history);
    messages
}

/// The kept conversations, newest first.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct History {
    pub conversations: Vec<Conversation>,
}

/// How many conversations are kept.
pub const KEEP: usize = 500;

impl History {
    pub fn parse(text: &str) -> History {
        serde_json::from_str(text).unwrap_or_default()
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// Puts a conversation first, replacing an older copy of it.
    pub fn put(&mut self, conversation: Conversation) {
        self.conversations.retain(|c| c.id != conversation.id);
        self.conversations.insert(0, conversation);
        self.conversations.truncate(KEEP);
    }

    pub fn get(&self, id: &str) -> Option<&Conversation> {
        self.conversations.iter().find(|c| c.id == id)
    }

    pub fn remove(&mut self, id: &str) {
        self.conversations.retain(|c| c.id != id);
    }

    pub fn search(&self, query: &str) -> Vec<&Conversation> {
        self.conversations.iter().filter(|c| c.matches(query)).collect()
    }
}

/// Whether typed text reads like a question worth answering as you type: a question mark,
/// a question word first, or at least four words.
pub fn looks_like_question(text: &str) -> bool {
    let text = text.trim();
    if text.chars().count() < 8 {
        return false;
    }
    if text.ends_with('?') {
        return true;
    }
    let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
    const STARTS: &[&str] = &[
        "what", "who", "whom", "which", "when", "where", "why", "how", "is", "are", "was", "were", "does", "do", "did",
        "can", "could", "should", "would", "define", "explain",
    ];
    (words.len() >= 2 && STARTS.contains(&words[0].as_str())) || words.len() >= 4
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(q: &str, a: &str) -> Turn {
        Turn { question: q.into(), answer: a.into(), ..Default::default() }
    }

    #[test]
    fn keeps_and_finds_conversations() {
        let mut history = History::default();
        history.put(Conversation {
            id: "1".into(),
            started: 1,
            turns: vec![turn("Why is the sky blue?", "Rayleigh scattering.")],
        });
        history.put(Conversation {
            id: "2".into(),
            started: 2,
            turns: vec![turn("Capital of Australia?", "Canberra.")],
        });
        assert_eq!(history.conversations[0].id, "2");
        assert_eq!(history.search("rayleigh").len(), 1);
        assert_eq!(history.search("").len(), 2);
        history.put(Conversation {
            id: "1".into(),
            started: 1,
            turns: vec![turn("Why is the sky blue?", "x"), turn("And sunsets?", "y")],
        });
        assert_eq!(history.conversations.len(), 2);
        assert_eq!(history.conversations[0].turns.len(), 2);
        let back = History::parse(&history.to_json());
        assert_eq!(back.conversations, history.conversations);
        assert_eq!(History::parse("not json").conversations.len(), 0);
    }

    #[test]
    fn writes_markdown() {
        let mut t = turn("When did he go blind?", "By seven [1].");
        t.sources = vec![Passage {
            book: "Wikipedia".into(),
            title: "Ray Charles".into(),
            url: "https://en.wikipedia.org/wiki/Ray_Charles".into(),
            text: String::new(),
        }];
        let c = Conversation {
            id: "1".into(),
            started: 0,
            turns: vec![t, Turn { unchecked: true, ..turn("And later?", "He kept playing.") }],
        };
        assert_eq!(
            c.markdown(),
            "## When did he go blind?\n\nBy seven [\\[1\\]](https://en.wikipedia.org/wiki/Ray_Charles).\n\nSources:\n\n1. [Ray Charles](https://en.wikipedia.org/wiki/Ray_Charles) · Wikipedia\n\n## And later?\n\nHe kept playing.\n\n_From the model's own knowledge, unchecked._\n"
        );
        assert_eq!(c.title(), "When did he go blind?");
    }

    #[test]
    fn builds_follow_ups() {
        let earlier = vec![turn("Who was Ray Charles?", "A singer.")];
        let messages = follow_up_messages("Be brief.", &earlier, "When was he born?", &[], true);
        let roles: Vec<&str> = messages.iter().map(|m| m.role).collect();
        assert_eq!(roles, ["system", "user", "assistant", "user"]);
        assert_eq!(messages[3].content, "When was he born?");
        let messages = follow_up_messages("", &earlier, "When?", &[], true);
        assert_eq!(messages.iter().map(|m| m.role).collect::<Vec<_>>(), ["user", "assistant", "user"]);
    }

    #[test]
    fn spots_questions() {
        assert!(looks_like_question("capital of australia?"));
        assert!(looks_like_question("how tall is everest"));
        assert!(looks_like_question("ray charles blind age when"));
        assert!(!looks_like_question("notepad"));
        assert!(!looks_like_question("visual studio"));
        assert!(!looks_like_question("why"));
    }
}
