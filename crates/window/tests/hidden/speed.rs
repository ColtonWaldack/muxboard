//! Measures speed: 12 terminals on screen, first idle, then with 4 of them printing as fast as they
//! can while something is typed into a fifth. Not one of the checks. An optimized build that still
//! lets a stand-in for the window in:
//!
//!     cargo build --profile perf -p muxboard
//!     cargo test --profile perf -p muxboard-window --test hidden -- speed
//!
//! The window is not shown, so what the graphics card does with a frame is not in the numbers.

use crate::hidden::*;
use anyhow::{Context as _, Result};
use std::process::Command;
use std::time::{Duration, Instant};

const FRAME: Duration = Duration::from_micros(16_667);

/// Processor seconds used so far, and memory in MB, of a process.
fn used(id: u32) -> Result<(f64, f64)> {
    let said = if WINDOWS {
        let script = format!("$p = Get-Process -Id {id}; '{{0}} {{1}}' -f $p.TotalProcessorTime.TotalMilliseconds, $p.PrivateMemorySize64");
        Command::new("powershell.exe").args(["-NoProfile", "-Command", &script]).output()?
    } else {
        // Minutes and seconds, and KB.
        let script = format!("ps -o time=,rss= -p {id} | awk '{{ n = split($1, t, \":\"); s = 0; for (i = 1; i <= n; i++) s = s * 60 + t[i]; print s * 1000, $2 * 1024 }}'");
        Command::new("sh").args(["-c", &script]).output()?
    };
    let said = String::from_utf8_lossy(&said.stdout).replace(',', ".");
    let mut numbers = said.split_whitespace().filter_map(|number| number.parse::<f64>().ok());
    let (time, memory) = numbers.next().zip(numbers.next()).context("the system does not say")?;
    Ok((time / 1000.0, memory / 1024.0 / 1024.0))
}

fn middle(sorted: &[f64], part: f64) -> f64 {
    sorted.get((sorted.len() as f64 * part) as usize).or(sorted.last()).copied().unwrap_or_default()
}

/// Draws as a screen would for a while. Returns how long each frame took to put together, in
/// milliseconds, from the shortest to the longest.
async fn frames(on: &mut Hidden, time: Duration) -> Result<Vec<f64>> {
    let (started, mut took) = (Instant::now(), vec![]);
    while started.elapsed() < time {
        let frame = Instant::now();
        on.draw()?;
        took.push(frame.elapsed().as_secs_f64() * 1000.0);
        on.cx.background_executor().timer(FRAME.saturating_sub(frame.elapsed())).await;
    }
    took.sort_by(f64::total_cmp);
    Ok(took)
}

pub async fn run(on: &mut Hidden) -> Result<()> {
    let daemon = on.daemon.as_ref().context("no background process")?.child.id();
    on.with(|board, _, _| board.new_terminal_outside())?;
    on.until("a terminal", |board, _| board.front.is_some()).await?;
    on.prompt().await?;
    // Three columns of four rows.
    let mut columns = vec![on.front()?];
    for _ in 0..2 {
        split(on, if WINDOWS { "alt+shift+=" } else { "cmd+d" }).await?;
        columns.push(on.front()?);
    }
    let mut panes = vec![];
    for column in columns {
        on.with(|board, window, cx| board.focus_pane(column, window, cx))?;
        panes.push(column);
        for _ in 0..3 {
            split(on, if WINDOWS { "alt+shift+-" } else { "cmd+shift+d" }).await?;
            panes.push(on.front()?);
        }
    }
    for pane in &panes {
        on.with(|board, window, cx| board.focus_pane(*pane, window, cx))?;
        on.prompt().await?;
    }
    println!("{} terminals", panes.len());

    sleep(3000, &on.cx).await;
    let before = used(daemon)?.0;
    sleep(8000, &on.cx).await;
    let (after, memory) = used(daemon)?;
    println!("idle: background process {:.2}% of a core, {memory:.0} MB", (after - before) / 8.0 * 100.0);
    let still = frames(on, Duration::from_secs(3)).await?;
    println!("idle: a frame takes {:.2} ms to put together, 95% within {:.2} ms", middle(&still, 0.5), middle(&still, 0.95));

    let stream = if WINDOWS {
        "$x = 'x' * 60; $i = 0; while ($true) { $i++; [Console]::Out.WriteLine(\"$([char]27)[32m$i$([char]27)[0m $x\") }"
    } else {
        "i=0; while :; do i=$((i+1)); printf '\\033[32m%d\\033[0m %060d\\n' $i 0; done"
    };
    let printing = panes[panes.len() - 4..].to_vec();
    for pane in &printing {
        on.with(|board, window, cx| board.focus_pane(*pane, window, cx))?;
        on.enter(stream)?;
    }
    let typing = panes[0];
    on.with(|board, window, cx| board.focus_pane(typing, window, cx))?;
    frames(on, Duration::from_secs(2)).await?;
    let (us, them, started) = (used(std::process::id())?.0, used(daemon)?.0, Instant::now());
    let busy = frames(on, Duration::from_secs(8)).await?;
    let took = started.elapsed().as_secs_f64();
    let (ours, theirs) = (used(std::process::id())?, used(daemon)?);
    println!("4 printing: a frame takes {:.1} ms to put together, 95% within {:.1} ms, the longest {:.1} ms", middle(&busy, 0.5), middle(&busy, 0.95), middle(&busy, 1.0));
    println!("4 printing: window {:.0}% of a core and {:.0} MB, background process {:.0}% and {:.0} MB", (ours.0 - us) / took * 100.0, ours.1, (theirs.0 - them) / took * 100.0, theirs.1);

    let mut waits = vec![];
    for n in 1..=100 {
        let pressed = Instant::now();
        on.press("q")?;
        while on.with(|board, _, _| board.panes[&typing].screen.text().join("").matches('q').count())? < n {
            on.draw()?;
            sleep(1, &on.cx).await;
        }
        waits.push(pressed.elapsed().as_secs_f64() * 1000.0);
        frames(on, Duration::from_millis(80)).await?;
    }
    waits.sort_by(f64::total_cmp);
    println!("typing meanwhile: half of the keys within {:.0} ms, 95% within {:.0} ms, the slowest {:.0} ms", middle(&waits, 0.5), middle(&waits, 0.95), middle(&waits, 1.0));

    for pane in printing {
        on.with(|board, window, cx| board.focus_pane(pane, window, cx))?;
        let pressed = Instant::now();
        on.press("ctrl+c")?;
        on.prompt().await?;
        println!("Ctrl+C: the prompt is back after {} ms", pressed.elapsed().as_millis());
    }
    Ok(())
}

async fn split(on: &mut Hidden, key: &str) -> Result<()> {
    let before = on.with(|board, _, _| panes_on_screen(board))?;
    on.press(key)?;
    on.until("another pane", |board, _| panes_on_screen(board) > before).await
}
