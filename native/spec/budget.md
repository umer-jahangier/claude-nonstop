# Resource budget

The aim: with the app window closed, a user can't notice claude-nonstop is running. True zero isn't possible, but this is close.

## Limits on Windows

Release builds, plugged in, measured after 2 minutes of settling.

| What | Limit |
|---|---|
| Notch, nothing happening | 5 ms of CPU and 5 wake-ups in 60 s |
| Notch, icon moving | 30 ms of CPU in 60 s |
| Notch, memory (private working set) | 10 MB closed, 40 MB with the panel open, back under 10 MB within 15 s of closing |
| Desktop Window Manager, icon moving | No more than 0.5% of one core above the same screen without the notch |
| Notch hidden, locked or full screen | Same as nothing happening |
| Gateway, nothing happening, steps 1 to 7 | 10 ms of CPU and 10 wake-ups in 60 s |
| Gateway, after step 8 | Not running |
| One hook | Claude Code waits 5 ms or less |
| App window closed | No process left, checked 5 s after closing |

If a limit turns out impossible, stop and show me the measurements. Don't change the number.

## What was measured already

On Linux, in a test setup with no accounts and the gateway's scheduled checks off. These show the approach works. They are not Windows numbers.

| 60 seconds | CPU | Wake-ups | Resident memory | Private memory |
|---|---|---|---|---|
| Small Rust notch, nothing happening | 0.07 ms | 2 | 2.7 MB | 0.2 MB |
| Same, state changing every second | 8.4 ms | 60 | 2.7 MB | 0.2 MB |
| Node gateway 1.27.0, nothing happening | 8.7 ms | 222 | 49.4 MB | 47.2 MB |

One hook, average of 30 runs: starting Node took 28 ms of CPU, a tiny Rust program 0.9 ms. An HTTP hook starts nothing.

Gateway starting from nothing: about 50 ms. **Expect it to be slower on Windows**, where it also starts PowerShell to unlock the key vault.

The test program is in `native/reference/linux-notch-test`. It has no transparency, animation, panel or window tracking, so the real one will use more.

## Measuring

Write `native/measure`, a small Rust program that starts nothing by itself: give it a process name and a number of seconds, and it prints one line of JSON.

- Windows: `QueryProcessCycleTime` and `GetProcessTimes` for CPU, `GetProcessMemoryInfo` with `PROCESS_MEMORY_COUNTERS_EX2` for the private working set, and the change in each thread's context switches for wake-ups.
- macOS: `proc_pid_rusage`. Linux: `/proc`, as in `native/reference/linux-notch-test/measure.py`.

Then a test, `native/notch/tests/budget.rs`, that starts a fake gateway and the real release build, plays each situation and fails when a limit is broken. CI runs it on Windows with limits doubled, because shared runners are noisy. The strict run is on a real PC before each release.

## Habits that keep it low

- Block on something: `GetMessage`, a socket read, a file watch. Never a repeating timer.
- Movement belongs to the system compositor. If our process wakes for each frame, it is wrong.
- Draw once, keep the bitmap, draw again only when the content changes.
- Build the panel when it opens and free it after it closes.
- Skip any update that changes nothing on screen.
- Clocks tick only while someone can see them. When closed, one timer for the next reset is enough.
