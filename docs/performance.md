# Performance

Measured on 2026-12-22, and again on 2026-12-23 with the new sidebar, with `app/scripts/perf.mjs` and a release build of the daemon, on Windows 11 with a fast desktop processor. The page ran in headless Edge and reached the daemon through the dev server, which adds a few milliseconds to every key. The real window has not been measured.

"Of a core" means of one processor core. This machine has 8.

| | Limit | Measured |
|---|---|---|
| 12 panes, all idle | under 1% of a core | daemon 0.0%, page 0.4% |
| An agent at work, spinner turning | 5% | page 3.5%, daemon 0.0% |
| Typing while 4 other panes print without end | no visible lag | half of the keys within 15 ms, 95% within 21 ms |
| Ctrl+C in a pane that prints without end | | prompt back within 56 ms |
| Memory of the daemon, idle and then printing | no growth | 4 MB, then steady at 19 MB |
| Script memory of the page, printing | no growth | 20 to 45 MB, up and down |

The two last runs agree to within a few percent. In two of seven earlier runs 95% of the keys took 86 and 102 ms, with single frames of 130 to 290 ms. The page was never blocked for 50 ms in the runs that recorded it, so the delay came from outside it.

With 4 panes printing, the page uses about one core. That is the drawing of 4 terminals at the screen's full rate.

## What the measuring led to

- The spinner turned smoothly at first, which took 12.6% of a core for as long as any agent was working. In 8 steps it took 4.7 to 6% as a CSS animation, with single readings of up to 15%. A timer that sets the same 8 steps takes 3.1 to 3.5%, so that is what turns it now.
- A busy program's output comes in pieces of about 450 bytes. The daemon now sends the first at once and gathers the rest for 5 ms.
- A window that falls behind is sent nothing more until it has caught up, and then a replay. Before, everything piled up in the page.

## Not measured

- The real app window, on either system.
- Hours of use. Memory was watched for 30 seconds of the heaviest output, where it stayed level.
