mod commands;
mod daemon;
mod hooks;

use clap::{Parser, Subcommand, ValueEnum};
use muxboard_core::model::{Dir, Id, NeedKind};
use std::process::ExitCode;

/// Drives muxboard from scripts and agent hooks. Inside a pane, commands act on that pane.
#[derive(Parser)]
#[command(name = "muxboard", version, arg_required_else_help = true)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Mark a pane as needing you
    Notify {
        /// "permission" waits for an answer, "done" only until you look
        #[arg(long, value_enum, default_value = "done")]
        kind: Kind,
        #[arg(long)]
        pane: Option<Id>,
        #[arg(required = true)]
        text: Vec<String>,
    },
    /// Show or remove a short text on a tab's row
    #[command(subcommand)]
    Status(Status),
    /// Split a pane, and print the new pane's number
    Split {
        #[arg(value_enum)]
        direction: Direction,
        #[arg(long)]
        pane: Option<Id>,
        /// What to run in it, after --. The default is what the split pane runs
        #[arg(last = true)]
        command: Vec<String>,
    },
    /// Work with tabs
    #[command(subcommand)]
    Tab(Tab),
    /// Type text into a pane
    Send {
        #[arg(long)]
        pane: Option<Id>,
        /// Press Enter after it
        #[arg(long)]
        enter: bool,
        text: String,
    },
    /// List every pane with its number and state
    List {
        #[arg(long)]
        json: bool,
    },
    /// Add, remove or show muxboard's hooks in an agent's own settings
    #[command(subcommand)]
    Hooks(Hooks),
    /// End the background process, and with it every terminal
    Stop,
    /// Run the background process that owns the terminals
    Daemon,
}

#[derive(Subcommand)]
enum Status {
    Set {
        #[arg(long)]
        pane: Option<Id>,
        key: String,
        text: String,
    },
    Clear {
        #[arg(long)]
        pane: Option<Id>,
        key: String,
    },
}

#[derive(Subcommand)]
enum Tab {
    /// Open a tab, and print its pane's number
    New {
        #[arg(long)]
        workspace: Option<Id>,
        #[arg(long)]
        name: Option<String>,
        /// What to run in it, after --. The default is your shell
        #[arg(last = true)]
        command: Vec<String>,
    },
    /// Name a pane's tab. Without a name it goes by its agent's session again
    Rename {
        #[arg(long)]
        pane: Option<Id>,
        name: Vec<String>,
    },
}

#[derive(Subcommand)]
enum Hooks {
    Install {
        agent: hooks::Agent,
        /// Show what would be added, and change nothing
        #[arg(long)]
        dry_run: bool,
    },
    Uninstall { agent: hooks::Agent },
    Show { agent: hooks::Agent },
}

#[derive(Clone, Copy, ValueEnum)]
enum Kind {
    Done,
    Permission,
}

#[derive(Clone, Copy, ValueEnum)]
enum Direction {
    Right,
    Down,
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Before the argument parser, which would answer a mistake with exit code 2. From a hook,
    // that code tells the agent to stop what it is doing.
    if args.first().is_some_and(|first| first == "hook") {
        std::panic::set_hook(Box::new(|_| {}));
        let _ = std::panic::catch_unwind(|| hooks::run(&args[1..]));
        return ExitCode::SUCCESS;
    }
    match run(Cli::parse().command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("muxboard: {why}");
            ExitCode::FAILURE
        }
    }
}

fn run(command: Command) -> Result<(), String> {
    match command {
        Command::Notify { kind, pane, text } => {
            let kind = match kind {
                Kind::Done => NeedKind::Done,
                Kind::Permission => NeedKind::Permission,
            };
            commands::notify(pane, kind, text.join(" "))
        }
        Command::Status(Status::Set { pane, key, text }) => commands::set_status(pane, key, text),
        Command::Status(Status::Clear { pane, key }) => commands::clear_status(pane, key),
        Command::Split { direction, pane, command } => {
            let dir = match direction {
                Direction::Right => Dir::Right,
                Direction::Down => Dir::Down,
            };
            commands::split(pane, dir, command)
        }
        Command::Tab(Tab::New { workspace, name, command }) => commands::new_tab(workspace, name, command),
        Command::Tab(Tab::Rename { pane, name }) => commands::rename_tab(pane, name.join(" ")),
        Command::Send { pane, enter, text } => commands::send(pane, text, enter),
        Command::List { json } => commands::list(json),
        Command::Hooks(Hooks::Install { agent, dry_run }) => hooks::install(agent, dry_run),
        Command::Hooks(Hooks::Uninstall { agent }) => hooks::uninstall(agent),
        Command::Hooks(Hooks::Show { agent }) => hooks::show(agent),
        Command::Stop => commands::stop(),
        Command::Daemon => daemon::run().map_err(|err| err.to_string()),
    }
}
