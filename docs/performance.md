# Performance

Measured in December 2026 on Windows 11 and a fast desktop processor with 8 cores, with [`speed.rs`](../crates/window/tests/hidden/speed.rs) and optimized builds. The window was the real one with 12 terminals in it, but it was not shown on a screen. So what the graphics card does with a frame is not in these numbers.

"Of a core" means of one processor core. Both of two runs are given where they differ.

| | Measured |
|---|---|
| Daemon with 12 idle terminals | 0.0% of a core, 4 MB |
| Putting a frame together, idle | 1.4 ms, 95% within 1.9 ms |
| The same while 4 terminals print without end | 1.6 and 1.7 ms, 95% within 2.2 ms, the longest 2.8 ms |
| Processor time meanwhile | window 6 and 12% of a core, daemon 30 and 48% |
| Memory meanwhile | window 144 MB, daemon 18 MB |
| A key typed meanwhile in a fifth terminal, until its letter is there | half within 13 ms, 95% within 18 ms, the slowest 164 ms |
| Ctrl+C in a terminal that prints without end, until the prompt is back | mostly 60 ms, up to 570 ms |

A screen that shows 60 frames per second leaves 16.7 ms for each.

After Ctrl+C the program goes on printing at full speed until the shell has noticed. muxboard passes the key on at once, and has no output waiting that would still have to be shown.

## What measuring led to

- A busy program's output comes in pieces of about 450 bytes. The daemon sends the first at once and gathers the rest for 5 ms.
- A window that falls behind is sent nothing more until it has caught up, and then a replay. Before, everything piled up in it.
- The spinner beside a working agent moves in 8 steps instead of smoothly, so that the window is not drawn 60 times a second for as long as any agent works.

## Not measured

- The window on a screen, and anything on a Mac.
- Hours of use.
