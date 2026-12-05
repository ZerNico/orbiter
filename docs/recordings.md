# Recordings

With **Record whole sessions** on an account (off by default, for debugging), each connection saves
the server's frames to `recordings/<account>-<time>.rec` in the data directory, for replays and
tests: a one-line header (`orbiter-recording 2 <protocol hash>`), then per frame the milliseconds
since the account's first connection started, the body's length (both 4-byte big-endian) and the
body. A failed write stops the recording with a warning in the log. The frames never contain the
login, so no session id is written.

**Save replay on death** (Misc, on by default) keeps each connection's last ten
minutes of frames in memory (at most 10 MB) and, when the hero dies, saves them as
`recordings/<account>-death-<unix seconds>.rec`, in the same format, after the connection's frames
up to the ship (and the latest ship after a jump) so a replay builds the world. The account's log
lines of that window go beside it in `<same name>.log`. The 20 newest per account are kept; the
stats' Deaths view links each death to its replay and log.
