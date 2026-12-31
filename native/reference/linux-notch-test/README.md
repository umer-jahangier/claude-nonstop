# Test notch

The small program behind the numbers in `native/spec/budget.md`. It is a proof that the approach is light, not a start for the real one: X11 only, no transparency, no movement, no panel.

`notchtest <port> <ui token>` shows a 72 × 28 window and blocks until the gateway or the screen has something to say. `hook` is a tiny stand-in for a hook program.

`python3 measure.py 60 name=<pid>` prints CPU time, wake-ups and memory over 60 seconds. Linux only.

The test takes the token on the command line, which the real program must not do.
