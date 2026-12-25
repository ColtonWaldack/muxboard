//! Finds web addresses and file names in a line of terminal text, and writes file names the way a
//! shell reads them. Whether a file exists is for the daemon to say.

use crate::project::is_invisible;
use std::ops::Range;

#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    Web(String),
    File { name: String, line: Option<u32> },
}

/// Something in a text that may be a link, and which of its characters it covers.
#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    pub place: Range<usize>,
    pub target: Target,
}

/// In quotes a longer name than this is not looked for.
const LONGEST_QUOTED: usize = 260;

/// Everything in the text that may be a link. They can overlap: the first that exists counts.
pub fn find(text: &str) -> Vec<Link> {
    let text: Vec<char> = text.chars().collect();
    let mut links = web(&text);
    let taken: Vec<Range<usize>> = links.iter().map(|link| link.place.clone()).collect();
    links.extend(quoted(&text));
    links.extend(plain(&text, &taken));
    links
}

fn starts_with(text: &[char], start: &str) -> bool {
    start.chars().enumerate().all(|(at, c)| text.get(at) == Some(&c))
}

fn string(text: &[char]) -> String {
    text.iter().collect()
}

fn web(text: &[char]) -> Vec<Link> {
    let mut links = vec![];
    let mut at = 0;
    while at < text.len() {
        if !starts_with(&text[at..], "http://") && !starts_with(&text[at..], "https://") {
            at += 1;
            continue;
        }
        let ends = |c: &char| c.is_whitespace() || c.is_control() || "\"'`<>\\^{|}".contains(*c);
        let mut end = text[at..].iter().position(ends).map_or(text.len(), |length| at + length);
        let count = |end: usize, wanted: &str| text[at..end].iter().filter(|c| wanted.contains(**c)).count();
        // The sentence around it can go on right behind it. A closing bracket belongs to the
        // address only if it was opened in it.
        while end > at {
            let last = text[end - 1];
            if ".,;:!?".contains(last) || ")]".contains(last) && count(end, ")]") > count(end, "([") {
                end -= 1;
            } else {
                break;
            }
        }
        if text[at..end].iter().filter(|c| **c == '/').count() >= 2 && text[end - 1] != ':' && end - at > "https://".len() {
            links.push(Link { place: at..end, target: Target::Web(string(&text[at..end])) });
        }
        at = end.max(at + 1);
    }
    links
}

/// Names in quotes, which can have spaces in them. Python puts the line after them.
fn quoted(text: &[char]) -> Vec<Link> {
    let mut links = vec![];
    let mut at = 0;
    while at < text.len() {
        let quote = text[at];
        at += 1;
        if !"\"'`".contains(quote) {
            continue;
        }
        let Some(length) = text[at..].iter().position(|c| "\"'`".contains(*c)) else { break };
        let place = at..at + length;
        if text[place.end] != quote || length == 0 || length > LONGEST_QUOTED {
            continue;
        }
        at = place.end + 1;
        let name = string(&text[place.clone()]);
        if looks_like_file(&name) {
            let line = starts_with(&text[at..], ", line ").then(|| number(&text[at + ", line ".len()..])).flatten();
            links.push(Link { place, target: Target::File { name, line: line.map(|(line, _)| line) } });
        }
    }
    links
}

fn plain(text: &[char], taken: &[Range<usize>]) -> Vec<Link> {
    let ends = |c: char| c.is_whitespace() || c.is_control() || "\"'`<>|:*?()[]{},;=".contains(c);
    let mut links = vec![];
    let mut at = 0;
    while at < text.len() {
        if ends(text[at]) {
            at += 1;
            continue;
        }
        let start = at;
        // A drive such as `C:` is part of the name.
        if text[at].is_ascii_alphabetic() && text.get(at + 1) == Some(&':') && matches!(text.get(at + 2), Some('\\' | '/')) {
            at += 2;
        }
        while at < text.len() && !ends(text[at]) {
            at += 1;
        }
        let mut end = at;
        while end > start && text[end - 1] == '.' {
            end -= 1;
        }
        let name = string(&text[start..end]);
        if !looks_like_file(&name) || taken.iter().any(|other| start < other.end && end > other.start) {
            continue;
        }
        let (line, suffix) = line_behind(&text[end..]).unzip();
        links.push(Link { place: start..end + suffix.unwrap_or(0), target: Target::File { name, line } });
    }
    links
}

/// The number that a text starts with, and how many characters it takes.
fn number(text: &[char]) -> Option<(u32, usize)> {
    let digits = text.iter().take_while(|c| c.is_ascii_digit()).count();
    Some((string(&text[..digits]).parse().ok()?, digits))
}

/// The line that is given behind a name: `:12`, `:12:5`, `(12)` or `(12,5)`.
fn line_behind(text: &[char]) -> Option<(u32, usize)> {
    let (line, digits) = number(text.get(1..)?)?;
    let end = 1 + digits;
    match text[0] {
        ':' => {
            let column = text.get(end).filter(|c| **c == ':').and_then(|_| number(&text[end + 1..]));
            Some((line, column.map_or(end, |(_, digits)| end + 1 + digits)))
        }
        '(' if text.get(end) == Some(&')') => Some((line, end + 1)),
        '(' if text.get(end) == Some(&',') => {
            let from = end + 1 + usize::from(text.get(end + 1) == Some(&' '));
            let (_, digits) = number(text.get(from..)?)?;
            (text.get(from + digits) == Some(&')')).then_some((line, from + digits + 1))
        }
        _ => None,
    }
}

/// It has a folder in it or an ending, and is not a number such as `1.5`.
fn looks_like_file(name: &str) -> bool {
    let chars: Vec<char> = name.chars().collect();
    let separator = |c: char| c == '/' || c == '\\';
    let folder = chars.windows(2).any(|pair| separator(pair[0]) && !separator(pair[1]) && pair[1] != '.');
    let ending = name.rsplit_once('.').is_some_and(|(_, ending)| {
        (1..=12).contains(&ending.chars().count()) && ending.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-')
    });
    (folder || ending) && !name.chars().all(|c| c.is_ascii_digit() || c == '.')
}

/// The longest address that is shown whole.
const LONGEST_SHOWN: usize = 120;

/// Leaves out the middle of a text that is too long.
pub fn shorten(text: &str, most: usize) -> String {
    let count = text.chars().count();
    if count <= most {
        return text.to_string();
    }
    let half = most / 2;
    text.chars().take(half).chain(['…']).chain(text.chars().skip(count - half)).collect()
}

/// An address or a path as it is shown before it is opened. If an address could pass for another
/// one, because it is long or has a name in front of its host, the host comes first.
pub fn shown(address: &str) -> String {
    let address: String = address.chars().filter(|c| !is_invisible(*c)).collect();
    let short = shorten(&address, LONGEST_SHOWN);
    let Some(rest) = address.strip_prefix("https://").or(address.strip_prefix("http://")) else { return short };
    // Browsers take a backslash for a slash, and any number of them.
    let host = rest.trim_start_matches(['/', '\\']).split(['/', '\\', '?', '#']).next().unwrap_or_default();
    let real = host.rsplit('@').next().unwrap_or_default();
    if real == host && short == address {
        return address;
    }
    // Who a host belongs to is at its end.
    let skipped = real.chars().count().saturating_sub(LONGEST_SHOWN / 2);
    let end: String = real.chars().skip(skipped).collect();
    format!("{}{end}: {short}", if skipped > 0 { "…" } else { "" })
}

/// A path as it has to be typed in a pane whose folder is `cwd`, and that may be in the old command
/// `prompt` of Windows. None for one with control characters, which could run something.
pub fn quote_path(path: &str, windows: bool, cwd: &str, prompt: bool) -> Option<String> {
    const WSL: &str = r"\\wsl.localhost\";
    let in_wsl = |path: &str| path.get(..WSL.len()).is_some_and(|start| start.eq_ignore_ascii_case(WSL));
    if path.contains(|c: char| c.is_control()) {
        return None;
    }
    if windows && !in_wsl(cwd) {
        // PowerShell also takes the curly ones for quotes.
        let special = |c: char| matches!(c, '$' | '`' | '\u{2018}'..='\u{201f}');
        // The old command prompt knows only the straight ones, which no name can have in it.
        if prompt || !path.contains(special) {
            return Some(format!("\"{path}\""));
        }
        let twice = |c: char| matches!(c, '\'' | '\u{2018}'..='\u{201b}');
        let inside: String = path.chars().flat_map(|c| std::iter::repeat_n(c, if twice(c) { 2 } else { 1 })).collect();
        return Some(format!("'{inside}'"));
    }
    let mut inside = path.to_string();
    if in_wsl(path) {
        let rest = &path[WSL.len()..];
        inside = rest.find('\\').map_or(String::new(), |at| rest[at..].to_string());
    } else if windows && path.as_bytes().get(1..3) == Some(br":\") && path.as_bytes()[0].is_ascii_alphabetic() {
        inside = format!("/mnt/{}{}", path[..1].to_ascii_lowercase(), &path[2..]);
    }
    if windows {
        inside = inside.replace('\\', "/");
    }
    let safe = |c: char| c.is_alphanumeric() || "_-.,:/@+%".contains(c);
    Some(inside.chars().flat_map(|c| (!safe(c)).then_some('\\').into_iter().chain([c])).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The links in a line as `what:line`, in the order they would be tried.
    fn links(text: &str) -> Vec<String> {
        let said = |link: Link| match link.target {
            Target::Web(address) => address,
            Target::File { name, line } => name + &line.map(|line| format!(":{line}")).unwrap_or_default(),
        };
        find(text).into_iter().map(said).collect()
    }

    /// The part of the text that would be underlined for the first link.
    fn underlined(text: &str) -> String {
        let place = find(text)[0].place.clone();
        text.chars().skip(place.start).take(place.len()).collect()
    }

    #[test]
    fn compilers_and_tools_name_files_with_a_line_in_many_ways() {
        for (text, wanted) in [
            (r"  --> crates\core\src\gitx.rs:66:4", r"crates\core\src\gitx.rs:66"),
            ("src/a.ts(12,5): error TS2304: Cannot find name", "src/a.ts:12"),
            (r"C:\code\app\a.cs(7): warning", r"C:\code\app\a.cs:7"),
            ("    at run (/home/x/app.js:10:5)", "/home/x/app.js:10"),
            ("● Update(src/import/csv.rs)", "src/import/csv.rs"),
            ("modified:   README.md", "README.md"),
            ("package.json:3", "package.json:3"),
            ("src/größe/日本.md:4", "src/größe/日本.md:4"),
        ] {
            assert_eq!(links(text), [wanted], "{text}");
        }
        assert_eq!(links(r#"  File "C:\my app\x.py", line 12, in f"#)[0], r"C:\my app\x.py:12");
        assert_eq!(links("see ~/notes.md, ./run.sh and ../b/c."), ["~/notes.md", "./run.sh", "../b/c"]);
    }

    #[test]
    fn the_line_number_belongs_to_what_is_underlined_and_the_text_around_it_does_not() {
        assert_eq!(underlined("  --> src/a.rs:66:4 |"), "src/a.rs:66:4");
        assert_eq!(underlined("(see src/a.rs)"), "src/a.rs");
        assert_eq!(underlined(r#"open "my file.txt" now"#), "my file.txt");
    }

    #[test]
    fn a_web_address_ends_where_the_sentence_goes_on() {
        assert_eq!(links("Local: http://localhost:5173/"), ["http://localhost:5173/"]);
        assert_eq!(links("(https://en.wikipedia.org/wiki/A_(b)), and"), ["https://en.wikipedia.org/wiki/A_(b)"]);
        assert_eq!(links("See https://example.com/a?b=1&c=2#d."), ["https://example.com/a?b=1&c=2#d"]);
        assert_eq!(links("<https://example.com/x>"), ["https://example.com/x"]);
        assert_eq!(links("javascript://alert(1) data://x"), ["//alert:1", "//x"], "only the web is one, and the daemon refuses the rest");
    }

    #[test]
    fn ordinary_text_is_not_tried_as_a_file() {
        for text in ["took 1.5 s, version 2.13.0, done... ok", "running 3 tests", "", "https://", "\"", "a \"b"] {
            assert!(links(text).is_empty(), "{text}: {:?}", links(text));
        }
    }

    #[test]
    fn a_dropped_file_is_typed_so_that_the_shell_takes_it_as_one_name() {
        let typed = |path, windows, cwd| quote_path(path, windows, cwd, false).unwrap();
        assert_eq!(typed("/Users/x/my file (1).png", false, "/Users/x"), r"/Users/x/my\ file\ \(1\).png");
        assert_eq!(typed("/Users/x/größe.md", false, "/Users/x"), "/Users/x/größe.md");
        assert_eq!(typed("/tmp/$(rm x)`y`'z", false, "/"), r"/tmp/\$\(rm\ x\)\`y\`\'z");
        assert_eq!(typed(r"C:\a b\c.png", true, r"C:\code"), r#""C:\a b\c.png""#);
        assert_eq!(typed(r"C:\$HOME\it's", true, r"C:\code"), r"'C:\$HOME\it''s'");
        // PowerShell takes these for quotes too, and Windows allows them in names.
        assert_eq!(typed("C:\\report\u{201d};calc;\u{201c}.txt", true, r"C:\code"), "'C:\\report\u{201d};calc;\u{201c}.txt'");
        assert_eq!(typed("C:\\a\u{2019};calc;\u{2018}b", true, r"C:\code"), "'C:\\a\u{2019}\u{2019};calc;\u{2018}\u{2018}b'");
        assert_eq!(typed(r"C:\a b\c.png", true, r"\\wsl.localhost\Ubuntu\home"), r"/mnt/c/a\ b/c.png");
        assert_eq!(typed(r"\\wsl.localhost\Ubuntu\home\x", true, r"\\wsl.localhost\Ubuntu\home"), "/home/x");
        assert_eq!(quote_path("/tmp/a\nrm -rf x", false, "/", false), None, "a line break would run what follows it");
        assert_eq!(quote_path("C:\\a$&calc&.txt", true, "C:\\", true).unwrap(), "\"C:\\a$&calc&.txt\"");
    }

    #[test]
    fn an_address_that_could_pass_for_another_says_its_host_first() {
        for plain in ["https://example.com/a?b=c@d", "http://localhost:3000", "file:///C:/a/b.txt", "/home/sam/a.rs:12"] {
            assert_eq!(shown(plain), plain);
        }
        assert_eq!(shown("https://bank.example@evil.example/x"), "evil.example: https://bank.example@evil.example/x");
        assert_eq!(shown("https:///\\evil.example\\@bank.example"), "https:///\\evil.example\\@bank.example");
        assert_eq!(shown("https://a.example/\u{202e}gpj"), "https://a.example/gpj");
        let long = shown(&format!("https://bank.example&{}@evil.example/", "a".repeat(400)));
        assert!(long.starts_with("evil.example: https://bank.example&aaa") && long.chars().count() < 150, "{long}");
        let deep = shown(&format!("https://bank.example.{}evil.example/x", "a.".repeat(200)));
        assert!(deep.starts_with("…") && deep.split(": ").next().unwrap().ends_with("a.evil.example"), "{deep}");
        let path = shown(&format!("/{}/name.rs:7", "deep/".repeat(80)));
        assert!(path.starts_with("/deep/") && path.ends_with("deep//name.rs:7"), "{path}");
    }
}
