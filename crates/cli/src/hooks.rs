//! Agent hooks: adding them to an agent's own settings, removing them, and handling the calls
//! they make. muxboard never wraps an agent or changes how it is started.

use muxboard_core::attention::AgentEvent;
use muxboard_core::ipc::Client;
use muxboard_core::paths;
use muxboard_core::protocol::Request;
use muxboard_core::scanner::clean_text;
use serde_json::{json, Map, Value};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Agent {
    Claude,
    Codex,
}

const AGENTS: [Agent; 2] = [Agent::Claude, Agent::Codex];
const ALL_OFF: &str = "disableAllHooks is set there, so no hook runs at all.";

/// Longest a hook may hold up the agent that called it.
/// Normally a call takes about 30 ms, but with every core busy one has taken over 5 seconds.
const HOOK_LIMIT: Duration = Duration::from_secs(8);
const BACKUP_SUFFIX: &str = ".muxboard-bak";

// ---------- calls from hooks ----------

/// Handles `muxboard hook <agent> <event>`. It prints nothing and has no way to fail: agents
/// read a hook's output and exit code, and one of those codes means "do not continue".
pub fn run(args: &[String]) {
    let Some(pane) = std::env::var("MUXBOARD_PANE").ok().and_then(|pane| pane.parse().ok()) else { return };
    let [_agent, event, ..] = args else { return };
    std::thread::spawn(|| {
        std::thread::sleep(HOOK_LIMIT);
        std::process::exit(0);
    });
    let mut input = Vec::new();
    let _ = io::stdin().read_to_end(&mut input);
    let input: Value = serde_json::from_slice(&input).unwrap_or(Value::Null);
    let Some(event) = translate(event, &input) else { return };
    if let Ok(mut client) = Client::connect(&paths::data_dir(), "hook") {
        let prompt = input["prompt"].as_str().filter(|_| event == AgentEvent::Prompt).map(str::to_string);
        let _ = client.request(Request::Hook { pane, event, prompt });
    }
}

/// What a hook call means for the pane. None if it means nothing. Claude Code and Codex use the
/// same names, both for the events and for the fields.
fn translate(event: &str, input: &Value) -> Option<AgentEvent> {
    let text = |key: &str| input[key].as_str().unwrap_or_default().to_string();
    match event {
        "UserPromptSubmit" => Some(AgentEvent::Prompt),
        "PermissionRequest" => Some(AgentEvent::Permission { text: permission_text(input), tool: Some(tool_call(input)) }),
        "Notification" => matches!(
            input["notification_type"].as_str()?,
            "permission_prompt" | "elicitation_dialog" | "elicitation_url_dialog" | "agent_needs_input"
        )
        .then(|| AgentEvent::Permission { text: text("message"), tool: None }),
        "PostToolUse" => Some(AgentEvent::ToolDone { tool: tool_call(input), by_helper: input["agent_id"].is_string() }),
        "Stop" => (!waits_for_helpers(input)).then(|| AgentEvent::Done { text: summary(&text("last_assistant_message")) }),
        "StopFailure" => {
            let message = summary(&text("last_assistant_message"));
            let reason = format!("Stopped: {}", text("error"));
            Some(AgentEvent::Done { text: if message.is_empty() { reason } else { message } })
        }
        "Interrupt" => Some(AgentEvent::Interrupted),
        "SessionEnd" => Some(AgentEvent::Ended),
        _ => None,
    }
}

/// The agent ended its turn only to wait for agents it started, whose results wake it up again.
fn waits_for_helpers(input: &Value) -> bool {
    let tasks = input["background_tasks"].as_array().map(Vec::as_slice).unwrap_or_default();
    tasks.iter().any(|task| matches!(task["type"].as_str(), Some("subagent" | "workflow")))
}

/// Tells one tool call from another. Events carry no common id for it, but the same input.
fn tool_call(input: &Value) -> String {
    let mut hasher = DefaultHasher::new();
    input["tool_input"].to_string().hash(&mut hasher);
    format!("{}:{:016x}", input["tool_name"].as_str().unwrap_or_default(), hasher.finish())
}

fn permission_text(input: &Value) -> String {
    let (tool, about) = (input["tool_name"].as_str().unwrap_or_default(), &input["tool_input"]);
    match tool {
        "" => return "Needs your permission".to_string(),
        "AskUserQuestion" => {
            if let Some(question) = about["questions"][0]["question"].as_str() {
                return clean_text(question);
            }
        }
        "ExitPlanMode" => return "Has a plan for you to review".to_string(),
        _ => {}
    }
    let cwd = input["cwd"].as_str().unwrap_or_default();
    let detail = ["command", "file_path", "path", "url", "pattern", "query"].iter().find_map(|key| match &about[*key] {
        Value::String(path) if key.ends_with("path") => Some(short_path(path, cwd).to_string()),
        Value::String(text) => Some(text.clone()),
        Value::Array(words) => Some(words.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" ")),
        _ => None,
    });
    clean_text(&format!("Allow {tool}? {}", detail.unwrap_or_default()))
}

/// A path inside `cwd` without that part, and the name alone of one outside it.
fn short_path<'a>(path: &'a str, cwd: &str) -> &'a str {
    let inside = path.strip_prefix(cwd).and_then(|rest| rest.strip_prefix(['/', '\\'])).filter(|_| !cwd.is_empty());
    inside.unwrap_or_else(|| path.rsplit(['/', '\\']).next().unwrap_or(path))
}

/// The first line that says something, without its Markdown.
fn summary(message: &str) -> String {
    let plain = |line: &str| {
        let line = line.trim_start_matches(['#', '>', ' ', '\t']);
        let line = ["- ", "* ", "+ "].iter().find_map(|bullet| line.strip_prefix(bullet)).unwrap_or(line);
        clean_text(&line.replace("**", "").replace('`', ""))
    };
    message.lines().map(plain).find(|line| !line.is_empty()).unwrap_or_default()
}

// ---------- installing ----------

/// The events muxboard listens to, each with the matcher that narrows it down, if any.
fn events(agent: Agent) -> &'static [(&'static str, Option<&'static str>)] {
    match agent {
        Agent::Claude => &[
            ("UserPromptSubmit", None),
            ("PermissionRequest", None),
            ("Notification", Some("permission_prompt|elicitation_dialog|elicitation_url_dialog|agent_needs_input")),
            ("PostToolUse", None),
            ("Stop", None),
            ("StopFailure", None),
            ("Interrupt", None),
            ("SessionEnd", None),
        ],
        Agent::Codex => &[
            ("UserPromptSubmit", None),
            ("PermissionRequest", None),
            ("PostToolUse", None),
            ("Stop", None),
            ("Interrupt", None),
            ("SessionEnd", None),
        ],
    }
}

/// How many seconds the agent is told to wait for a hook. For two events Codex accepts no more
/// than 3.
fn timeout(event: &str) -> u32 {
    if matches!(event, "Interrupt" | "SessionEnd") {
        3
    } else {
        10
    }
}

/// One hook entry. Claude Code can start a program directly, which is faster and needs no
/// quoting. Codex takes a command line.
fn handler(agent: Agent, event: &str, exe: &str) -> Value {
    match agent {
        Agent::Claude => {
            json!({ "type": "command", "command": exe, "args": ["hook", "claude", event], "timeout": timeout(event) })
        }
        Agent::Codex => {
            // Quoted only where needed: older versions of Codex break quotes on Windows.
            let program = if exe.contains(' ') { format!("\"{exe}\"") } else { exe.to_string() };
            json!({ "type": "command", "command": format!("{program} hook codex {event}"), "timeout": timeout(event) })
        }
    }
}

fn is_ours(handler: &Value) -> bool {
    let Some(command) = handler["command"].as_str() else { return false };
    let (program, first) = match handler["args"].as_array() {
        Some(args) => (command, args.first().and_then(Value::as_str).unwrap_or_default()),
        None => {
            let split = match command.strip_prefix('"') {
                Some(quoted) => quoted.split_once("\" "),
                None => command.split_once(' '),
            };
            let Some((program, rest)) = split else { return false };
            (program, rest.split(' ').next().unwrap_or_default())
        }
    };
    let name = program.rsplit(['/', '\\']).next().unwrap_or_default().to_ascii_lowercase();
    first == "hook" && (name == "muxboard" || name == "muxboard.exe")
}

/// Takes our entries out of parsed settings, along with whatever only held them.
fn strip(settings: &mut Map<String, Value>) {
    let Some(Value::Object(hooks)) = settings.get_mut("hooks") else { return };
    let mut emptied = Vec::new();
    for (event, groups) in hooks.iter_mut() {
        let Some(groups) = groups.as_array_mut() else { continue };
        let before = groups.len();
        groups.retain_mut(|group| {
            let Some(handlers) = group.get_mut("hooks").and_then(Value::as_array_mut) else { return true };
            let had = handlers.len();
            handlers.retain(|handler| !is_ours(handler));
            handlers.len() == had || !handlers.is_empty()
        });
        if groups.is_empty() && before > 0 {
            emptied.push(event.clone());
        }
    }
    // `shift_remove` keeps the order of the rest.
    for event in &emptied {
        hooks.shift_remove(event);
    }
    if hooks.is_empty() && !emptied.is_empty() {
        settings.shift_remove("hooks");
    }
}

fn parse(text: &str) -> Result<Map<String, Value>, String> {
    serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|err| format!("it is not plain JSON ({err})"))
}

/// Writes settings as text in the style of `like`: its indentation, line ends and first and
/// last characters.
fn render(settings: &Map<String, Value>, like: &str) -> String {
    let second_line = like.lines().nth(1).unwrap_or_default();
    let indent = &second_line[..second_line.len() - second_line.trim_start().len()];
    let indent = if indent.is_empty() { "  " } else { indent };
    let mut out = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(indent.as_bytes());
    let mut serializer = serde_json::Serializer::with_formatter(&mut out, formatter);
    serde::Serialize::serialize(settings, &mut serializer).expect("JSON values serialise");
    let mut text = String::from_utf8(out).expect("JSON is UTF-8");
    if like.ends_with('\n') {
        text.push('\n');
    }
    if like.contains("\r\n") {
        text = text.replace('\n', "\r\n");
    }
    if like.starts_with('\u{feff}') {
        text.insert(0, '\u{feff}');
    }
    text
}

/// The settings with muxboard's hooks added, as text in the same style as `text`.
fn with_hooks(text: &str, agent: Agent, exe: &str) -> Result<String, String> {
    let mut settings = parse(text)?;
    strip(&mut settings);
    let hooks = settings.entry("hooks").or_insert_with(|| json!({}));
    let hooks = hooks.as_object_mut().ok_or("its \"hooks\" is not an object")?;
    for (event, matcher) in events(agent) {
        let groups = hooks.entry(*event).or_insert_with(|| json!([]));
        let groups = groups.as_array_mut().ok_or_else(|| format!("its \"{event}\" hooks are not a list"))?;
        let mut group = Map::new();
        if let Some(matcher) = matcher {
            group.insert("matcher".into(), json!(matcher));
        }
        group.insert("hooks".into(), json!([handler(agent, event, exe)]));
        groups.push(Value::Object(group));
    }
    Ok(render(&settings, text))
}

/// The settings with muxboard's hooks taken out.
fn without_hooks(text: &str) -> Result<String, String> {
    let mut settings = parse(text)?;
    strip(&mut settings);
    Ok(render(&settings, text))
}

/// The file an agent reads its hooks from.
fn settings_file(agent: Agent) -> Result<PathBuf, String> {
    let (variable, folder, file) = match agent {
        Agent::Claude => ("CLAUDE_CONFIG_DIR", ".claude", "settings.json"),
        Agent::Codex => ("CODEX_HOME", ".codex", "hooks.json"),
    };
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap_or_default();
    let own = std::env::var_os(variable).filter(|dir| !dir.is_empty());
    let dir = own.map(PathBuf::from).unwrap_or_else(|| PathBuf::from(home).join(folder));
    if !dir.is_dir() {
        return Err(format!("{} does not exist. Is the agent installed?", dir.display()));
    }
    Ok(dir.join(file))
}

fn read(file: &Path) -> Result<Option<String>, String> {
    match std::fs::read_to_string(file) {
        Ok(text) => Ok(Some(text)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(format!("{} could not be read: {err}", file.display())),
    }
}

fn write(file: &Path, text: &str) -> Result<(), String> {
    std::fs::write(file, text).map_err(|err| format!("{} could not be written: {err}", file.display()))
}

fn backup_of(file: &Path) -> PathBuf {
    let mut name = file.as_os_str().to_owned();
    name.push(BACKUP_SUFFIX);
    PathBuf::from(name)
}

fn own_path() -> Result<String, String> {
    // Set by the muxboard command inside WSL, where this program has another path.
    if let Ok(program) = std::env::var("MUXBOARD_HOOK_PROGRAM") {
        return Ok(program);
    }
    std::env::current_exe().map(|exe| exe.to_string_lossy().into_owned()).map_err(|err| err.to_string())
}

fn print_hooks(agent: Agent, exe: &str) {
    for (event, matcher) in events(agent) {
        let entry = handler(agent, event, exe);
        let args: Vec<&str> = entry["args"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let only = matcher.map(|matcher| format!("  (only {matcher})")).unwrap_or_default();
        println!("  {event}: {} {}{only}", entry["command"].as_str().unwrap_or_default(), args.join(" "));
    }
}

pub fn install(agent: Agent, dry_run: bool) -> Result<(), String> {
    let (file, exe) = (settings_file(agent)?, own_path()?);
    let before = read(&file)?;
    let text = before.as_deref().unwrap_or("{}\n");
    let refused = |why| format!("{} was left alone: {why}", file.display());
    let after = with_hooks(text, agent, &exe).map_err(refused)?;
    if after == text {
        println!("The hooks are already in {}.", file.display());
        return Ok(());
    }
    println!("Hooks for {}:", file.display());
    print_hooks(agent, &exe);
    if dry_run {
        println!("Nothing was changed.");
        return Ok(());
    }
    // Only a file without our hooks is worth going back to.
    if before.is_some() && without_hooks(text).map_err(refused)? == text {
        // A copy keeps who may read it, as the file can hold keys.
        std::fs::copy(&file, backup_of(&file)).map_err(|err| format!("{} could not be copied: {err}", file.display()))?;
    }
    write(&file, &after)?;
    println!("Added. Everything else in the file is as it was. To undo: muxboard hooks uninstall {}", name(agent));
    match agent {
        Agent::Claude => println!("Claude Code uses them from its next session on."),
        Agent::Codex => println!("Codex asks you to approve new hooks. Start it and enter /hooks to do so."),
    }
    if all_off(&after) {
        println!("Note: {ALL_OFF}");
    }
    Ok(())
}

pub fn uninstall(agent: Agent) -> Result<(), String> {
    let file = settings_file(agent)?;
    let text = read(&file)?.unwrap_or_default();
    if text.is_empty() || !has_hooks(&text) {
        println!("There are no muxboard hooks in {}.", file.display());
        return Ok(());
    }
    let mut cleaned = without_hooks(&text).map_err(|why| format!("{} was left alone: {why}", file.display()))?;
    // If nothing else changed since, go back to the very text there was, however it was laid out.
    let backup = backup_of(&file);
    if let Some(original) = read(&backup)?.filter(|original| parse(original).ok() == parse(&cleaned).ok()) {
        cleaned = original;
        let _ = std::fs::remove_file(&backup);
    }
    write(&file, &cleaned)?;
    println!("Removed the muxboard hooks from {}.", file.display());
    Ok(())
}

pub fn show(agent: Agent) -> Result<(), String> {
    let file = settings_file(agent)?;
    let installed = read(&file)?.is_some_and(|text| has_hooks(&text));
    println!("muxboard's hooks are {}installed in {}:", if installed { "" } else { "not " }, file.display());
    print_hooks(agent, &own_path()?);
    Ok(())
}

/// What the settings dialog shows: for every agent whether it has muxboard's hooks, which is null
/// if they cannot be added, and what is worth knowing about that.
pub fn agents() -> Value {
    let about = |agent| {
        let look = || -> Result<_, String> { read(&settings_file(agent)?).map(Option::unwrap_or_default) };
        let (connected, note) = match look() {
            Ok(text) => (json!(has_hooks(&text)), (has_hooks(&text) && all_off(&text)).then(|| ALL_OFF.to_string())),
            Err(why) => (Value::Null, Some(why)),
        };
        json!({ "agent": name(agent), "connected": connected, "note": note })
    };
    AGENTS.map(about).into()
}

pub fn named(wanted: &str) -> Result<Agent, String> {
    AGENTS.into_iter().find(|agent| name(*agent) == wanted).ok_or_else(|| format!("there are no hooks for {wanted}"))
}

/// Whether the agent is told to run no hook at all.
fn all_off(text: &str) -> bool {
    parse(text).is_ok_and(|settings| settings.get("disableAllHooks") == Some(&Value::Bool(true)))
}

fn has_hooks(text: &str) -> bool {
    parse(text).is_ok_and(|settings| {
        let mut stripped = settings.clone();
        strip(&mut stripped);
        stripped != settings
    })
}

fn name(agent: Agent) -> &'static str {
    match agent {
        Agent::Claude => "claude",
        Agent::Codex => "codex",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use AgentEvent::*;

    const EXE: &str = "/opt/muxboard/muxboard";

    fn on(event: &str, input: Value) -> Option<AgentEvent> {
        translate(event, &input)
    }

    fn permission_text(input: Value) -> String {
        match on("PermissionRequest", input) {
            Some(Permission { text, .. }) => text,
            other => panic!("expected a permission event, got {other:?}"),
        }
    }

    #[test]
    fn the_plain_events_translate_one_to_one() {
        assert_eq!(on("UserPromptSubmit", json!({ "prompt": "hi" })), Some(Prompt));
        assert_eq!(on("Interrupt", json!({ "source": "user", "reason": "stop" })), Some(Interrupted));
        assert_eq!(on("SessionEnd", json!({ "reason": "other" })), Some(Ended));
        assert_eq!(on("SubagentStop", json!({})), None);
        assert_eq!(on("PreToolUse", json!({})), None);
    }

    #[test]
    fn a_permission_request_says_what_it_is_about() {
        assert_eq!(
            permission_text(json!({ "tool_name": "Bash", "tool_input": { "command": "npm test", "description": "Run tests" } })),
            "Allow Bash? npm test"
        );
        assert_eq!(
            permission_text(json!({ "tool_name": "Edit", "cwd": "/code/app", "tool_input": { "file_path": "/code/app/src/b.rs" } })),
            "Allow Edit? src/b.rs"
        );
        // A row is narrow, and of a long path its end says most.
        assert_eq!(
            permission_text(json!({ "tool_name": "Write", "cwd": "C:\\code\\app", "tool_input": { "file_path": "C:\\code\\apple\\notes.txt" } })),
            "Allow Write? notes.txt"
        );
        assert_eq!(
            permission_text(json!({ "tool_name": "Write", "cwd": "C:\\code\\app", "tool_input": { "file_path": "C:\\code\\app\\src\\a.rs" } })),
            "Allow Write? src\\a.rs"
        );
        assert_eq!(
            permission_text(json!({ "tool_name": "shell", "tool_input": { "command": ["bash", "-lc", "ls"] } })),
            "Allow shell? bash -lc ls"
        );
        assert_eq!(permission_text(json!({ "tool_name": "mcp__x__y", "tool_input": {} })), "Allow mcp__x__y?");
        assert_eq!(permission_text(json!({})), "Needs your permission");
    }

    #[test]
    fn questions_and_plans_read_as_what_they_are() {
        let question = json!({ "tool_name": "AskUserQuestion", "tool_input": { "questions": [{ "question": "Which database?" }] } });
        assert_eq!(permission_text(question), "Which database?");
        assert_eq!(permission_text(json!({ "tool_name": "ExitPlanMode", "tool_input": { "plan": "..." } })), "Has a plan for you to review");
    }

    #[test]
    fn a_finished_tool_matches_the_request_for_the_same_call_only() {
        let call = |command: &str| json!({ "tool_name": "Bash", "tool_input": { "command": command } });
        let asked = match on("PermissionRequest", call("npm test")) {
            Some(Permission { tool: Some(tool), .. }) => tool,
            other => panic!("got {other:?}"),
        };
        let finished = |by_helper| Some(ToolDone { tool: asked.clone(), by_helper });
        assert_eq!(on("PostToolUse", call("npm test")), finished(false));
        assert_ne!(on("PostToolUse", call("npm run build")), finished(false));
        let mut in_helper = call("npm test");
        in_helper["agent_id"] = json!("a1");
        assert_eq!(on("PostToolUse", in_helper), finished(true));
    }

    #[test]
    fn only_notices_that_wait_for_an_answer_count() {
        let notice = |kind: &str| on("Notification", json!({ "notification_type": kind, "message": "Claude needs you" }));
        let waiting = Some(Permission { text: "Claude needs you".into(), tool: None });
        assert_eq!(notice("permission_prompt"), waiting);
        assert_eq!(notice("elicitation_dialog"), waiting);
        // It arrives a minute after every finished turn, also one that was read long ago.
        assert_eq!(notice("idle_prompt"), None);
        assert_eq!(notice("auth_success"), None);
    }

    #[test]
    fn a_finished_turn_is_summed_up_by_its_first_line() {
        let done = |message: &str| on("Stop", json!({ "last_assistant_message": message }));
        assert_eq!(done("\n\n## **All** `6` tests pass\n\nMore."), Some(Done { text: "All 6 tests pass".into() }));
        assert_eq!(done("- first item\n- second"), Some(Done { text: "first item".into() }));
        assert_eq!(done("snake_case and 2 * 3 stay"), Some(Done { text: "snake_case and 2 * 3 stay".into() }));
        assert_eq!(on("Stop", json!({})), Some(Done { text: String::new() }));
    }

    #[test]
    fn a_turn_that_waits_for_its_own_helpers_is_not_finished() {
        let stop = |kind: &str| on("Stop", json!({ "last_assistant_message": "ok", "background_tasks": [{ "id": "1", "type": kind, "status": "running" }] }));
        assert_eq!(stop("subagent"), None);
        assert_eq!(stop("workflow"), None);
        // A dev server in the background runs for good. It does not mean the turn goes on.
        assert_eq!(stop("shell"), Some(Done { text: "ok".into() }));
    }

    #[test]
    fn a_turn_that_failed_says_why() {
        let failed = json!({ "error": "rate_limit", "last_assistant_message": "API Error: Rate limit reached" });
        assert_eq!(on("StopFailure", failed), Some(Done { text: "API Error: Rate limit reached".into() }));
        assert_eq!(on("StopFailure", json!({ "error": "rate_limit" })), Some(Done { text: "Stopped: rate_limit".into() }));
    }

    const WITH_HOOKS: &str = r#"{
  "permissions": {
    "allow": []
  },
  "hooks": {
    "PostToolUse": [
      {
        "matcher": "Bash|Edit",
        "hooks": [
          {
            "type": "command",
            "command": "node \"C:/Users/me/hook.js\"",
            "timeout": 5
          }
        ]
      }
    ],
    "SessionStart": []
  },
  "note": "naïve ✓"
}
"#;

    #[test]
    fn installing_and_removing_gives_the_original_back_byte_for_byte() {
        for text in [WITH_HOOKS.to_string(), WITH_HOOKS.replace('\n', "\r\n"), "{\n  \"model\": \"opus\"\n}".into(), "{\n    \"a\": {\n        \"b\": 1\n    }\n}\n".into(), format!("\u{feff}{WITH_HOOKS}")] {
            for agent in [Agent::Claude, Agent::Codex] {
                let added = with_hooks(&text, agent, EXE).unwrap();
                assert_ne!(added, text);
                assert_eq!(without_hooks(&added).unwrap(), text);
            }
        }
    }

    #[test]
    fn everything_that_was_there_stays() {
        let added: Value = serde_json::from_str(&with_hooks(WITH_HOOKS, Agent::Claude, EXE).unwrap()).unwrap();
        let before: Value = serde_json::from_str(WITH_HOOKS).unwrap();
        assert_eq!(added["permissions"], before["permissions"]);
        assert_eq!(added["note"], before["note"]);
        assert_eq!(added["hooks"]["PostToolUse"][0], before["hooks"]["PostToolUse"][0]);
        assert_eq!(added["hooks"]["PostToolUse"].as_array().unwrap().len(), 2);
        for (event, _) in events(Agent::Claude) {
            assert!(added["hooks"][event].is_array(), "{event}");
        }
    }

    #[test]
    fn claude_gets_a_program_and_its_arguments_and_codex_a_command_line() {
        let added: Value = serde_json::from_str(&with_hooks("{}", Agent::Claude, EXE).unwrap()).unwrap();
        let hook = &added["hooks"]["Stop"][0]["hooks"][0];
        assert_eq!(hook["command"], EXE);
        assert_eq!(hook["args"], json!(["hook", "claude", "Stop"]));
        assert!(added["hooks"]["Notification"][0]["matcher"].as_str().unwrap().contains("permission_prompt"));

        let added: Value = serde_json::from_str(&with_hooks("{}", Agent::Codex, EXE).unwrap()).unwrap();
        assert_eq!(added["hooks"]["Stop"][0]["hooks"][0]["command"], format!("{EXE} hook codex Stop"));
        let spaced = with_hooks("{}", Agent::Codex, "/my apps/muxboard").unwrap();
        assert!(spaced.contains(r#""\"/my apps/muxboard\" hook codex Stop""#), "{spaced}");
        assert_eq!(without_hooks(&spaced).unwrap(), "{}");
    }

    #[test]
    fn installing_again_replaces_what_an_older_install_left() {
        let old = with_hooks(WITH_HOOKS, Agent::Claude, "C:\\old place\\muxboard.exe").unwrap();
        assert_eq!(with_hooks(&old, Agent::Claude, EXE).unwrap(), with_hooks(WITH_HOOKS, Agent::Claude, EXE).unwrap());
        let codex = with_hooks(WITH_HOOKS, Agent::Codex, "C:\\old place\\muxboard.exe").unwrap();
        assert_eq!(with_hooks(&codex, Agent::Codex, EXE).unwrap(), with_hooks(WITH_HOOKS, Agent::Codex, EXE).unwrap());
    }

    #[test]
    fn hooks_that_only_resemble_ours_are_left_alone() {
        let text = r#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"echo muxboard hook"},{"type":"command","command":"/bin/notmuxboard","args":["hook","claude","Stop"]}]}]}}"#;
        let kept: Value = serde_json::from_str(&without_hooks(text).unwrap()).unwrap();
        assert_eq!(kept, serde_json::from_str::<Value>(text).unwrap());
    }

    #[test]
    fn settings_that_cannot_be_understood_are_refused() {
        for bad in ["{ // a comment\n}", "[]", r#"{"hooks": 3}"#, r#"{"hooks": {"Stop": {}}}"#] {
            assert!(with_hooks(bad, Agent::Claude, EXE).is_err(), "{bad}");
        }
    }
}
