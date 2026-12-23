//! Picks the few escape sequences muxboard cares about out of a pane's output, as it streams.
//! It only reads: the output itself goes to the terminal unchanged.

/// What a pane's output said.
#[derive(Debug, Clone, PartialEq)]
pub enum Signal {
    /// The current folder: OSC 7, or OSC 9;9 on Windows.
    Cwd(String),
    /// A notification: OSC 9, OSC 99 or OSC 777.
    Notify { title: String, body: String },
    Bell,
    /// The title of the terminal's window: OSC 0 or OSC 2.
    Title(String),
    /// From muxboard's own shell integration: OSC 6973;run;name and OSC 6973;done;code.
    CommandStart { name: String },
    CommandEnd { code: Option<i32> },
}

/// Longest sequence that is kept. Longer ones, such as inline images, are skipped to their end.
const MAX_SEQUENCE: usize = 4096;
/// Longest text taken from a sequence.
const MAX_TEXT: usize = 300;

const ESC: u8 = 0x1b;
const BEL: u8 = 0x07;
const CAN: u8 = 0x18;
const SUB: u8 = 0x1a;

#[derive(Default, Clone, Copy)]
enum State {
    #[default]
    Ground,
    Escape,
    Osc,
    OscEscape,
    /// Inside a sequence whose contents do not matter here, such as DCS.
    Skip,
    SkipEscape,
}

/// Parts of a kitty notification that has not been finished yet.
#[derive(Default)]
struct Kitty {
    id: String,
    title: String,
    body: String,
}

#[derive(Default)]
pub struct Scanner {
    state: State,
    sequence: Vec<u8>,
    too_long: bool,
    kitty: Kitty,
}

impl Scanner {
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<Signal> {
        let mut signals = Vec::new();
        for &byte in bytes {
            self.state = match (self.state, byte) {
                (State::Ground, ESC) => State::Escape,
                (State::Ground, BEL) => {
                    signals.push(Signal::Bell);
                    State::Ground
                }
                (State::Ground, _) => State::Ground,

                (State::Osc, BEL) | (State::OscEscape, b'\\') => {
                    if !self.too_long {
                        signals.extend(self.osc());
                    }
                    State::Ground
                }
                (State::Osc | State::Skip, CAN | SUB) => State::Ground,
                (State::Osc, ESC) => State::OscEscape,
                (State::Osc, _) => {
                    if self.sequence.len() < MAX_SEQUENCE {
                        self.sequence.push(byte);
                    } else {
                        self.too_long = true;
                    }
                    State::Osc
                }

                (State::Skip, ESC) => State::SkipEscape,
                (State::Skip, _) => State::Skip,
                (State::SkipEscape, b'\\') => State::Ground,

                // An escape inside a sequence that does not end it cancels it and starts anew.
                (State::Escape | State::OscEscape | State::SkipEscape, _) => match byte {
                    b']' => {
                        self.sequence.clear();
                        self.too_long = false;
                        State::Osc
                    }
                    b'P' | b'_' | b'^' | b'X' => State::Skip,
                    ESC => State::Escape,
                    BEL => {
                        signals.push(Signal::Bell);
                        State::Ground
                    }
                    _ => State::Ground,
                },
            };
        }
        signals
    }

    fn osc(&mut self) -> Option<Signal> {
        let sequence = String::from_utf8_lossy(&self.sequence).into_owned();
        let (code, rest) = sequence.split_once(';')?;
        match code {
            "0" | "2" => Some(Signal::Title(clean_text(rest))),
            "7" => folder_from_url(rest).and_then(folder_said),
            "9" => osc_9(rest),
            "99" => self.osc_99(rest),
            "777" => {
                let (title, body) = rest.strip_prefix("notify;")?.split_once(';').unwrap_or((&rest[7..], ""));
                notification(title, body)
            }
            "6973" => match rest.split_once(';')? {
                ("run", name) => Some(Signal::CommandStart { name: clean_text(name) }),
                ("done", code) => Some(Signal::CommandEnd { code: code.trim().parse().ok() }),
                _ => None,
            },
            _ => None,
        }
    }

    /// The kitty form: `key=value` pairs separated by colons, then a payload. A notification may
    /// come in several parts with the same id; `d=0` says that more follow.
    // Base64 payloads (e=1) count as a notification without text. Decode them if an
    // agent turns out to send them.
    fn osc_99(&mut self, rest: &str) -> Option<Signal> {
        let (metadata, payload) = rest.split_once(';')?;
        let value = |key: &str| metadata.split(':').find_map(|pair| pair.strip_prefix(key)?.strip_prefix('='));
        let part = value("p").unwrap_or("title");
        if !matches!(part, "title" | "body" | "icon" | "buttons" | "sound") {
            return None; // A query, or closing one that was shown.
        }
        let id = value("i").unwrap_or("");
        if self.kitty.id != id {
            self.kitty = Kitty { id: id.to_string(), ..Kitty::default() };
        }
        if value("e") != Some("1") {
            match part {
                "title" if self.kitty.title.len() < MAX_SEQUENCE => self.kitty.title.push_str(payload),
                "body" if self.kitty.body.len() < MAX_SEQUENCE => self.kitty.body.push_str(payload),
                _ => {}
            }
        }
        if value("d") == Some("0") {
            return None;
        }
        let done = std::mem::take(&mut self.kitty);
        Some(Signal::Notify { title: clean_text(&done.title), body: clean_text(&done.body) })
    }
}

fn notification(title: &str, body: &str) -> Option<Signal> {
    let (title, body) = (clean_text(title), clean_text(body));
    (!title.is_empty() || !body.is_empty()).then_some(Signal::Notify { title, body })
}

/// A folder that is worth believing. A real one with control characters in its name is not
/// followed, because the name is shown and printed in other places.
fn folder_said(folder: String) -> Option<Signal> {
    (!folder.is_empty() && !folder.contains(char::is_control)).then_some(Signal::Cwd(folder))
}

/// OSC 9 is a notification, unless it starts with a number of its own: those are commands of
/// ConEmu and Windows Terminal, of which only 9 (the current folder) matters here.
fn osc_9(rest: &str) -> Option<Signal> {
    let (first, argument) = rest.split_once(';').unwrap_or((rest, ""));
    if first.is_empty() || !first.bytes().all(|byte| byte.is_ascii_digit()) {
        return notification("", rest);
    }
    if first == "9" { folder_said(argument.trim_matches('"').to_string()) } else { None }
}

/// The path in a `file://` address, whichever computer it names.
pub fn folder_from_url(url: &str) -> Option<String> {
    let after_scheme = url.strip_prefix("file://")?;
    let slash = after_scheme.find('/')?;
    let (host, path) = (&after_scheme[..slash], percent_decode(&after_scheme[slash..]));
    if host == "wsl.localhost" {
        return Some(format!(r"\\wsl.localhost{}", path.replace('/', "\\")));
    }
    let windows = path.as_bytes().get(2) == Some(&b':') && path.as_bytes()[1].is_ascii_alphabetic();
    Some(if windows { path[1..].replace('/', "\\") } else { path })
}

fn percent_decode(text: &str) -> String {
    let hex = |byte: Option<&u8>| byte.and_then(|byte| (*byte as char).to_digit(16));
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match (bytes[i], hex(bytes.get(i + 1)), hex(bytes.get(i + 2))) {
            (b'%', Some(high), Some(low)) => {
                out.push((high * 16 + low) as u8);
                i += 3;
            }
            (byte, ..) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// One line of plain text for the interface: no control characters, not too long.
pub fn clean_text(text: &str) -> String {
    // The last range is marks that reverse the direction of the text around them.
    let hidden = |c: char| c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let visible: String = text.chars().filter(|c| c.is_whitespace() || !hidden(*c)).collect();
    visible.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_TEXT).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan(bytes: &[u8]) -> Vec<Signal> {
        Scanner::default().feed(bytes)
    }

    fn notify(title: &str, body: &str) -> Signal {
        Signal::Notify { title: title.into(), body: body.into() }
    }

    fn cwd(path: &str) -> Signal {
        Signal::Cwd(path.into())
    }

    #[test]
    fn plain_output_and_other_sequences_say_nothing() {
        assert_eq!(scan(b"hello\r\n\x1b[31mred\x1b[0m \x1b]1;an icon\x07\x1b]8;;http://x\x1b\\link\x1b]8;;\x1b\\"), vec![]);
    }

    #[test]
    fn a_bell_is_reported() {
        assert_eq!(scan(b"done\x07"), vec![Signal::Bell]);
    }

    #[test]
    fn a_bell_that_ends_a_sequence_is_not_a_bell() {
        assert_eq!(scan(b"\x1b]9;hi\x07"), vec![notify("", "hi")]);
        assert_eq!(scan(b"\x1b]1;icon\x07\x07"), vec![Signal::Bell]);
    }

    #[test]
    fn notifications_in_their_three_forms() {
        assert_eq!(scan(b"\x1b]9;Build finished\x1b\\"), vec![notify("", "Build finished")]);
        assert_eq!(scan(b"\x1b]777;notify;Claude Code;Waiting; for you\x07"), vec![notify("Claude Code", "Waiting; for you")]);
        assert_eq!(scan(b"\x1b]99;;Hello\x1b\\"), vec![notify("Hello", "")]);
    }

    #[test]
    fn a_kitty_notification_sent_in_parts_is_one_notification() {
        let parts = b"\x1b]99;i=7:d=0:p=title;Claude Code\x1b\\\x1b]99;i=7:d=0:p=body;Needs your \x1b\\\x1b]99;i=7:p=body;permission\x1b\\";
        assert_eq!(scan(parts), vec![notify("Claude Code", "Needs your permission")]);
        // Claude Code ends with an empty part that only sets what a click does.
        let empty_end = b"\x1b]99;i=8:d=0:p=title;T\x1b\\\x1b]99;i=8:p=body:d=0;B\x1b\\\x1b]99;i=8:d=1:a=focus;\x1b\\";
        assert_eq!(scan(empty_end), vec![notify("T", "B")]);
    }

    #[test]
    fn a_kitty_query_or_close_is_not_a_notification() {
        assert_eq!(scan(b"\x1b]99;i=1:p=?;\x1b\\\x1b]99;i=1:p=close;\x1b\\"), vec![]);
    }

    #[test]
    fn progress_and_other_windows_terminal_commands_are_not_notifications() {
        assert_eq!(scan(b"\x1b]9;4;1;50\x1b\\\x1b]9;4\x07\x1b]9;12\x07"), vec![]);
        assert_eq!(scan(b"\x1b]9;3 tests failed\x07"), vec![notify("", "3 tests failed")]);
    }

    #[test]
    fn the_folder_comes_from_either_form() {
        assert_eq!(scan(b"\x1b]7;file://mac.local/Users/x/my%20code/%C3%A9\x1b\\"), vec![cwd("/Users/x/my code/é")]);
        assert_eq!(scan(b"\x1b]7;file://localhost/C:/code/app\x07"), vec![cwd(r"C:\code\app")]);
        assert_eq!(scan(b"\x1b]7;file:///tmp\x07"), vec![cwd("/tmp")]);
        // Git Bash and WSL, in the form that Windows knows the folder by.
        assert_eq!(scan(b"\x1b]7;file:///C:/code/app\x07"), vec![cwd(r"C:\code\app")]);
        assert_eq!(scan(b"\x1b]7;file://wsl.localhost/Ubuntu/home/x\x07"), vec![cwd(r"\\wsl.localhost\Ubuntu\home\x")]);
        assert_eq!(scan(b"\x1b]9;9;C:\\code\\app\x1b\\"), vec![cwd(r"C:\code\app")]);
        assert_eq!(scan(b"\x1b]9;9;\"C:\\code\\app\"\x1b\\"), vec![cwd(r"C:\code\app")]);
    }

    #[test]
    fn a_folder_that_makes_no_sense_is_ignored() {
        assert_eq!(scan(b"\x1b]7;http://x/y\x07\x1b]7;\x07\x1b]7;file://host\x07\x1b]9;9;\x07"), vec![]);
        assert_eq!(scan(b"\x1b]7;file:///a%zz%4\x07"), vec![cwd("/a%zz%4")], "a stray percent sign stays as it is");
    }

    #[test]
    fn command_marks_from_shell_integration() {
        assert_eq!(
            scan(b"\x1b]6973;run;npm run dev; echo\x1b\\\x1b]6973;done;3\x1b\\\x1b]6973;done;\x1b\\"),
            vec![
                Signal::CommandStart { name: "npm run dev; echo".into() },
                Signal::CommandEnd { code: Some(3) },
                Signal::CommandEnd { code: None },
            ]
        );
    }

    #[test]
    fn a_window_title_is_read_and_an_icon_title_is_not() {
        assert_eq!(scan("\x1b]0;\u{25d1} Fix; it\x07".as_bytes()), vec![Signal::Title("\u{25d1} Fix; it".into())]);
        assert_eq!(scan(b"\x1b]2;two\x1b\\"), vec![Signal::Title("two".into())]);
        assert_eq!(scan(b"\x1b]1;icon\x07\x1b]10;?\x07"), vec![]);
    }

    #[test]
    fn every_way_of_splitting_the_output_gives_the_same_signals() {
        let bytes = b"a\x07b\x1b]9;one\x1b\\c\x1b]7;file://h/tmp\x07\x1b[1m\x1b]777;notify;T;B\x1b\\\x1bPq#0;\x07~\x1b\\\x07";
        let whole = scan(bytes);
        assert_eq!(whole, vec![Signal::Bell, notify("", "one"), cwd("/tmp"), notify("T", "B"), Signal::Bell]);
        for at in 0..=bytes.len() {
            let mut scanner = Scanner::default();
            let mut signals = scanner.feed(&bytes[..at]);
            signals.extend(scanner.feed(&bytes[at..]));
            assert_eq!(signals, whole, "split at {at}");
        }
        let mut scanner = Scanner::default();
        let one_by_one: Vec<Signal> = bytes.iter().flat_map(|byte| scanner.feed(&[*byte])).collect();
        assert_eq!(one_by_one, whole);
    }

    #[test]
    fn a_sequence_cut_off_by_another_escape_gives_way_to_it() {
        assert_eq!(scan(b"\x1b]9;lost\x1b]9;kept\x07"), vec![notify("", "kept")]);
        assert_eq!(scan(b"\x1b]9;lost\x18\x07"), vec![Signal::Bell], "CAN cancels a sequence");
    }

    #[test]
    fn a_very_long_sequence_is_skipped_to_its_end() {
        let mut bytes = b"\x1b]1337;File=inline=1:".to_vec();
        bytes.extend(vec![b'A'; 3 * MAX_SEQUENCE]);
        bytes.extend(b"\x07\x1b]9;after\x07");
        assert_eq!(scan(&bytes), vec![notify("", "after")]);
    }

    #[test]
    fn garbage_does_not_panic() {
        let mut scanner = Scanner::default();
        let mut x = 0x2545_f491_4f6c_dd1du64;
        let noise: Vec<u8> = (0..200_000)
            .map(|i| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                // Mostly bytes that matter to the parser, so that it goes everywhere.
                if i % 3 == 0 { x as u8 } else { b"\x1b]\\;:9=79\x07P_%\xff"[(x % 14) as usize] }
            })
            .collect();
        for chunk in noise.chunks(37) {
            scanner.feed(chunk);
        }
    }

    #[test]
    fn a_folder_with_control_characters_is_not_believed() {
        assert_eq!(scan(b"\x1b]7;file:///tmp/%1b]52;c;eA==%07\x07"), vec![]);
        assert_eq!(scan(b"\x1b]7;file:///tmp/a%0ab\x07"), vec![]);
    }

    #[test]
    fn text_is_one_clean_line_of_limited_length() {
        assert_eq!(clean_text("  two\r\nlines\tand \u{1b}[31mcolour\u{7} "), "two lines and [31mcolour");
        assert_eq!(clean_text(&"é".repeat(1000)).chars().count(), MAX_TEXT);
        assert_eq!(scan(b"\x1b]9;bad \xff bytes\x07"), vec![notify("", "bad \u{fffd} bytes")]);
    }
}
