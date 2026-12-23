//! Decides whether a pane is idle, working, or needs you. Only explicit events count: what an
//! agent's hooks report, what a program asks for, and what the user does. Never output volume.

use crate::model::{NeedKind, PaneState};
use crate::scanner::clean_text;
use serde::{Deserialize, Serialize};

/// What an agent's hook reported, in terms that are the same for every agent.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum AgentEvent {
    /// The user sent a prompt, so a turn began.
    Prompt,
    /// The agent is waiting for an answer. `tool` identifies the call it is about, if known.
    Permission { text: String, tool: Option<String> },
    /// A tool call finished, so whatever it needed permission for was answered. Unless one of
    /// the agent's helpers made it, it also shows that the agent's turn is running.
    ToolDone { tool: String, by_helper: bool },
    /// The turn is over.
    Done { text: String },
    /// The user stopped the turn.
    Interrupted,
    /// The agent's session is over.
    Ended,
}

#[derive(Clone, Debug, PartialEq)]
struct Need {
    kind: NeedKind,
    text: String,
    since: u64,
    tool: Option<String>,
}

/// The attention state of one pane. `now` is Unix time in milliseconds throughout.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Attention {
    /// When the agent's current turn began.
    turn: Option<u64>,
    need: Option<Need>,
    /// An agent with hooks is running here, so what its output says is ignored.
    hooked: bool,
}

impl Attention {
    /// What to show. `focused` means this pane has the keyboard in a focused window.
    pub fn state(&self, focused: bool) -> PaneState {
        match (&self.need, self.turn) {
            (Some(need), _) if !focused => {
                PaneState::Needs { kind: need.kind, text: need.text.clone(), since: need.since }
            }
            (_, Some(since)) => PaneState::Working { since },
            _ => PaneState::Idle,
        }
    }

    pub fn agent(&mut self, event: AgentEvent, focused: bool, now: u64) {
        self.hooked = true;
        match event {
            AgentEvent::Prompt => {
                self.turn.get_or_insert(now);
                self.need = None;
            }
            AgentEvent::Permission { text, tool } => {
                self.turn.get_or_insert(now);
                self.ask(text, tool, now);
            }
            AgentEvent::ToolDone { tool, by_helper } => {
                if self.asking().is_some_and(|need| need.tool.is_none() || need.tool.as_ref() == Some(&tool)) {
                    self.need = None;
                }
                if !by_helper {
                    self.turn.get_or_insert(now);
                    self.seen(); // News of an earlier turn is out of date.
                }
            }
            AgentEvent::Done { text } => {
                self.turn = None;
                self.need = None;
                self.tell(&text, focused, now);
            }
            AgentEvent::Interrupted => {
                self.turn = None;
                self.need = None;
            }
            AgentEvent::Ended => self.agent_gone(),
        }
    }

    /// Whether an agent with hooks has a session here.
    pub fn has_agent(&self) -> bool {
        self.hooked
    }

    /// A notification or bell in the pane's output.
    pub fn in_band(&mut self, text: &str, focused: bool, now: u64) {
        if !self.hooked {
            self.tell(text, focused, now);
        }
    }

    /// Someone asked for attention by name, with `muxboard notify`.
    pub fn notify(&mut self, kind: NeedKind, text: &str, focused: bool, now: u64) {
        match kind {
            NeedKind::Permission => self.ask(text.to_string(), None, now),
            NeedKind::Done => self.tell(text, focused, now),
        }
    }

    /// The pane got the keyboard in a focused window. That settles news, but not a question.
    pub fn seen(&mut self) {
        self.need = self.need.take().filter(|need| need.kind == NeedKind::Permission);
    }

    /// Bytes were sent to the pane from the user's keyboard or terminal.
    pub fn typed(&mut self, input: &[u8]) {
        // Terminals also send reports about focus, the mouse and the cursor. Those, and arrow
        // keys, start with an escape. The Escape key itself is a lone one.
        let answer = input == b"\x1b" || input.first().is_some_and(|byte| *byte != 0x1b);
        if answer && self.asking().is_some() {
            self.need = None;
        }
    }

    /// No agent is running here any more: its session ended, or the shell is back at its prompt.
    pub fn agent_gone(&mut self) {
        self.turn = None;
        self.hooked = false;
        self.need = self.need.take().filter(|need| need.kind == NeedKind::Done);
    }

    fn asking(&self) -> Option<&Need> {
        self.need.as_ref().filter(|need| need.kind == NeedKind::Permission)
    }

    /// Something waits for an answer. This is remembered even in front of the user, who may
    /// leave without answering.
    fn ask(&mut self, text: String, tool: Option<String>, now: u64) {
        // The same question asked again keeps its first time, and its first text, which says more.
        let again = self.asking().is_some_and(|need| tool.is_none() || need.tool == tool);
        if !again {
            self.need = Some(Need { kind: NeedKind::Permission, text: clean_text(&text), since: now, tool });
        }
    }

    /// Something is worth knowing. In front of the user, it is known already.
    fn tell(&mut self, text: &str, focused: bool, now: u64) {
        if focused || self.asking().is_some() {
            return;
        }
        let text = clean_text(text);
        match &mut self.need {
            Some(_) if text.is_empty() => {} // A bell has no text to replace the old one with.
            Some(need) => need.text = text,
            None => self.need = Some(Need { kind: NeedKind::Done, text, since: now, tool: None }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use AgentEvent::*;

    const AWAY: bool = false;
    const HERE: bool = true;

    fn permission(text: &str) -> AgentEvent {
        Permission { text: text.into(), tool: Some("Bash:1".into()) }
    }

    fn tool_done(tool: &str) -> AgentEvent {
        ToolDone { tool: tool.into(), by_helper: false }
    }

    fn done(text: &str) -> AgentEvent {
        Done { text: text.into() }
    }

    fn needs(kind: NeedKind, text: &str, since: u64) -> PaneState {
        PaneState::Needs { kind, text: text.into(), since }
    }

    /// A pane nobody looks at, after these events at times 10, 20, 30...
    fn after(events: Vec<AgentEvent>) -> Attention {
        let mut pane = Attention::default();
        for (i, event) in events.into_iter().enumerate() {
            pane.agent(event, AWAY, (i as u64 + 1) * 10);
        }
        pane
    }

    #[test]
    fn a_new_pane_is_idle() {
        assert_eq!(Attention::default().state(AWAY), PaneState::Idle);
    }

    #[test]
    fn a_prompt_starts_work() {
        assert_eq!(after(vec![Prompt]).state(AWAY), PaneState::Working { since: 10 });
        assert_eq!(after(vec![Prompt]).state(HERE), PaneState::Working { since: 10 });
    }

    #[test]
    fn a_prompt_sent_during_a_turn_keeps_its_start() {
        assert_eq!(after(vec![Prompt, Prompt]).state(AWAY), PaneState::Working { since: 10 });
    }

    #[test]
    fn a_finished_turn_needs_you_until_you_look() {
        let mut pane = after(vec![Prompt, done("All 6 tests pass.")]);
        assert_eq!(pane.state(AWAY), needs(NeedKind::Done, "All 6 tests pass.", 20));
        pane.seen();
        assert_eq!(pane.state(AWAY), PaneState::Idle);
    }

    #[test]
    fn a_turn_that_finishes_in_front_of_you_never_needs_you() {
        let mut pane = after(vec![Prompt]);
        pane.agent(done("ok"), HERE, 20);
        assert_eq!(pane.state(HERE), PaneState::Idle);
        assert_eq!(pane.state(AWAY), PaneState::Idle, "and not after you leave either");
    }

    #[test]
    fn a_permission_request_needs_you() {
        assert_eq!(after(vec![Prompt, permission("Bash")]).state(AWAY), needs(NeedKind::Permission, "Bash", 20));
    }

    #[test]
    fn looking_at_a_permission_request_without_answering_does_not_settle_it() {
        let mut pane = after(vec![Prompt, permission("Bash")]);
        pane.seen();
        assert_eq!(pane.state(HERE), PaneState::Working { since: 10 }, "no alarm while you look at it");
        assert_eq!(pane.state(AWAY), needs(NeedKind::Permission, "Bash", 20), "it still waits once you leave");
    }

    #[test]
    fn a_permission_request_that_appears_in_front_of_you_waits_too_if_you_leave() {
        let mut pane = after(vec![Prompt]);
        pane.agent(permission("Bash"), HERE, 20);
        assert_eq!(pane.state(HERE), PaneState::Working { since: 10 });
        assert_eq!(pane.state(AWAY), needs(NeedKind::Permission, "Bash", 20));
    }

    #[test]
    fn typing_an_answer_settles_it_at_once_even_if_the_tool_runs_for_long() {
        for answer in [&b"1"[..], b"y", b"\r", b"\x1b"] {
            let mut pane = after(vec![Prompt, permission("Bash")]);
            pane.typed(answer);
            assert_eq!(pane.state(AWAY), PaneState::Working { since: 10 }, "{answer:?}");
        }
    }

    #[test]
    fn what_a_terminal_sends_by_itself_is_not_an_answer() {
        // Focus reports, a cursor report, mouse movement, and an arrow key.
        for noise in [&b"\x1b[I"[..], b"\x1b[O", b"\x1b[12;1R", b"\x1b[<35;10;10M", b"\x1b[B", b""] {
            let mut pane = after(vec![Prompt, permission("Bash")]);
            pane.typed(noise);
            assert_eq!(pane.state(AWAY), needs(NeedKind::Permission, "Bash", 20), "{noise:?}");
        }
    }

    #[test]
    fn a_request_answered_elsewhere_is_settled_when_its_tool_finishes() {
        let mut pane = after(vec![Prompt, permission("Bash")]);
        pane.agent(tool_done("Read:9"), AWAY, 30);
        assert_eq!(pane.state(AWAY), needs(NeedKind::Permission, "Bash", 20), "another tool in the same turn");
        pane.agent(tool_done("Bash:1"), AWAY, 40);
        assert_eq!(pane.state(AWAY), PaneState::Working { since: 10 });
    }

    #[test]
    fn a_request_without_a_known_tool_is_settled_by_any_tool() {
        let mut pane = after(vec![Prompt, Permission { text: "?".into(), tool: None }]);
        pane.agent(tool_done("Read:9"), AWAY, 30);
        assert_eq!(pane.state(AWAY), PaneState::Working { since: 10 });
    }

    #[test]
    fn an_agent_that_goes_on_by_itself_is_working_again() {
        // It was woken up by a background task, or the event for its prompt got lost.
        assert_eq!(after(vec![tool_done("Bash:1")]).state(AWAY), PaneState::Working { since: 10 });
        assert_eq!(after(vec![Prompt, done("ok"), tool_done("Bash:1")]).state(AWAY), PaneState::Working { since: 30 });
        assert_eq!(after(vec![Prompt, tool_done("Bash:1")]).state(AWAY), PaneState::Working { since: 10 });
    }

    #[test]
    fn a_helper_finishing_a_tool_does_not_reopen_a_turn_that_is_over() {
        let helper = ToolDone { tool: "Bash:1".into(), by_helper: true };
        assert_eq!(after(vec![Prompt, done("ok"), helper.clone()]).state(AWAY), needs(NeedKind::Done, "ok", 20));
        assert_eq!(after(vec![helper.clone()]).state(AWAY), PaneState::Idle);
        let settled = after(vec![Prompt, permission("Bash"), helper]);
        assert_eq!(settled.state(AWAY), PaneState::Working { since: 10 }, "but it settles its own question");
    }

    #[test]
    fn asking_again_for_the_same_thing_keeps_the_first_time_and_the_tool() {
        // Claude Code sends a second, vaguer notice about a prompt nobody has answered yet.
        let mut pane = after(vec![Prompt, permission("Bash: npm test"), Permission { text: "needs permission".into(), tool: None }]);
        assert_eq!(pane.state(AWAY), needs(NeedKind::Permission, "Bash: npm test", 20));
        pane.agent(tool_done("Read:9"), AWAY, 40);
        assert_eq!(pane.state(AWAY), needs(NeedKind::Permission, "Bash: npm test", 20));
    }

    #[test]
    fn a_second_request_with_its_own_tool_replaces_the_first() {
        let second = Permission { text: "Edit a.rs".into(), tool: Some("Edit:2".into()) };
        assert_eq!(after(vec![Prompt, permission("Bash"), second]).state(AWAY), needs(NeedKind::Permission, "Edit a.rs", 30));
    }

    #[test]
    fn finishing_replaces_an_open_request() {
        assert_eq!(after(vec![Prompt, permission("Bash"), done("ok")]).state(AWAY), needs(NeedKind::Done, "ok", 30));
    }

    #[test]
    fn a_new_prompt_settles_whatever_was_open() {
        assert_eq!(after(vec![Prompt, done("ok"), Prompt]).state(AWAY), PaneState::Working { since: 30 });
        assert_eq!(after(vec![Prompt, permission("Bash"), Prompt]).state(AWAY), PaneState::Working { since: 10 });
    }

    #[test]
    fn interrupting_a_turn_leaves_the_pane_idle() {
        assert_eq!(after(vec![Prompt, Interrupted]).state(AWAY), PaneState::Idle);
        assert_eq!(after(vec![Prompt, permission("Bash"), Interrupted]).state(AWAY), PaneState::Idle);
    }

    #[test]
    fn the_end_of_a_session_stops_work_but_keeps_news_you_have_not_seen() {
        assert_eq!(after(vec![Prompt, Ended]).state(AWAY), PaneState::Idle);
        assert_eq!(after(vec![Prompt, permission("Bash"), Ended]).state(AWAY), PaneState::Idle);
        assert_eq!(after(vec![Prompt, done("ok"), Ended]).state(AWAY), needs(NeedKind::Done, "ok", 20));
    }

    #[test]
    fn a_notification_in_the_output_needs_you_unless_you_are_there() {
        let mut pane = Attention::default();
        pane.in_band("Build finished", HERE, 10);
        assert_eq!(pane.state(AWAY), PaneState::Idle);
        pane.in_band("Build finished", AWAY, 20);
        assert_eq!(pane.state(AWAY), needs(NeedKind::Done, "Build finished", 20));
    }

    #[test]
    fn later_notifications_update_the_text_but_not_how_long_it_has_waited() {
        let mut pane = Attention::default();
        pane.in_band("first", AWAY, 10);
        pane.in_band("second", AWAY, 20);
        assert_eq!(pane.state(AWAY), needs(NeedKind::Done, "second", 10));
        pane.in_band("", AWAY, 30);
        assert_eq!(pane.state(AWAY), needs(NeedKind::Done, "second", 10), "a bell has no text to replace it with");
    }

    #[test]
    fn hooks_win_over_the_output_until_the_session_ends() {
        let mut pane = after(vec![Prompt]);
        pane.in_band("Claude is waiting", AWAY, 20);
        assert_eq!(pane.state(AWAY), PaneState::Working { since: 10 });
        pane.agent(Ended, AWAY, 30);
        pane.in_band("Build finished", AWAY, 40);
        assert_eq!(pane.state(AWAY), needs(NeedKind::Done, "Build finished", 40));
    }

    #[test]
    fn notify_counts_even_while_an_agent_with_hooks_is_running() {
        let mut pane = after(vec![Prompt]);
        pane.notify(NeedKind::Permission, "Pick a colour", AWAY, 20);
        assert_eq!(pane.state(AWAY), needs(NeedKind::Permission, "Pick a colour", 20));
        pane.typed(b"1");
        assert_eq!(pane.state(AWAY), PaneState::Working { since: 10 });
    }

    #[test]
    fn back_at_the_shell_prompt_no_agent_is_working_or_asking() {
        // An agent that crashed or was killed never says that it ended.
        for events in [vec![Prompt], vec![Prompt, permission("Bash")]] {
            let mut pane = after(events);
            pane.agent_gone();
            assert_eq!(pane.state(AWAY), PaneState::Idle);
            pane.in_band("now heard", AWAY, 90);
            assert_eq!(pane.state(AWAY), needs(NeedKind::Done, "now heard", 90));
        }
        let mut finished = after(vec![Prompt, done("ok")]);
        finished.agent_gone();
        assert_eq!(finished.state(AWAY), needs(NeedKind::Done, "ok", 20));
    }

    #[test]
    fn agent_events_travel_as_flat_json() {
        let json = r#"{"event":"permission","text":"Bash","tool":null}"#;
        let event: AgentEvent = serde_json::from_str(json).unwrap();
        assert_eq!(event, Permission { text: "Bash".into(), tool: None });
        assert_eq!(serde_json::to_string(&event).unwrap(), json);
    }
}
