# Featherload for Claude Code, Codex and Antigravity

**Your coding agents cannot see what their commands cost your PC. Featherload tells them, so they fix it themselves.**

Run a few agents at once and the PC crawls. A surprising part of that is waste no agent notices: a hidden browser drawing 3D on
the processor, or a `grep` that has been stuck for an hour. Featherload spots known waste, finds the chat that started it, and
gives that agent one short note with the cost and the better way. The agent changes its script, so the next runs are light too.

**This is an experiment.** It worked in a small test, but nobody has used it through a normal workday yet. Read
[what it cannot do](#what-it-cannot-do) before you install it.

It is not a queue and not a process killer. It never stops or changes a command. Its hook adds about 0.02 seconds after
each one.

![The same play-test before and after: 6.0 processor threads, then 0.5](docs/before-after.png)

## What it saves

Measured on one busy Windows 11 PC (32 threads). Details and limits: [docs/measurements.md](docs/measurements.md).

| | Without | With |
|---|---|---|
| Same tuning task, five fresh Claude agents each way, processor time per task | 1,017 s | 296 s |
| Agents that fixed the slow test script unasked | 0 of 5 | 5 of 5 |
| One real game's browser tests, processor time per run | 588 s | 37 s |
| The same tests, time to finish | 135 s | 37 s in two runs, one failed. Longer when the PC was full. [Why](docs/measurements.md#the-same-real-tests-both-ways) |
| Cost of Featherload itself | - | about 0.01 threads, 5 MB, 8 ms of processor time per command |

The tuning task was built around waste the rules know, so it shows what can happen, not what to expect.

In one recorded hour on that PC, the rules matched about 12% of all processor time, not counting our own work. That is the most it
could have affected, not a saving. Nearly all of it came from two places: one game's test script (7.8%) and a single stuck `grep`
(2.7%). If you already know which script is slow, fixing it yourself does the same job.

*Corrected on December 22, 2026: this page first said 16%. [What was wrong](docs/measurements.md#correction).*

## Install

Windows 10 or 11, 64-bit. You need [Rust](https://rustup.rs) until there are ready-made downloads.

    git clone https://github.com/finalpantasy/featherload
    cd featherload
    cargo install --path .
    featherload on

`on` adds one hook to each agent it finds. New chats pick it up. Codex asks once whether it may run the hook.
If your Windows user name has a space in it, install with `cargo install --path . --root C:\featherload` and run
`C:\featherload\bin\featherload on`.

    featherload status    what your agents cost right now
    featherload rules     what it looks for
    featherload off       take the hooks out and stop the watcher

## What the agent sees

> [featherload] Hidden browser drawing 3D on the processor in this chat: `node.exe test/play.mjs` (msedge.exe): 35 CPU-seconds so
> far, about 11.1 processor threads right now. It was launched with software drawing (SwiftShader). To use the graphics card,
> remove --disable-gpu, --use-gl/--use-angle=swiftshader and --enable-unsafe-swiftshader, and launch with --headless=new
> --use-angle=d3d11 (Playwright: channel 'chromium'). Keep software drawing only if a test compares exact pixels.

The agent still decides. In a trial where the task said to change only one file, the agent left the script alone and mentioned
the fix in its answer instead.

## What it looks for

| Rule | Why |
|---|---|
| Hidden browser drawing 3D on the processor | 588 against 37 processor-seconds for the same tests |
| `grep` stuck on patterns like `.{0,200}word.{0,200}` | `rg` took 0.4 s on a file where `grep` was unfinished after 400 s |
| Very large file searches | More than a minute of processor time usually means the wrong folder |

One more is a trial and off by default: too many `node --test` workers at once. In the recorded hour 5 runs had 92 workers between them.
Create an empty file `%USERPROFILE%\.featherload\try-test-crowds` to try it. Nobody has measured yet whether it helps.

A rule is one small text file. [Adding one](CONTRIBUTING.md) is the best way to help, and there is a list of
[good first issues](docs/good-first-issues.md).

## How it works

1. After each command the agent runs a tiny hook. It delivers waiting notes and makes sure the watcher is running.
2. The watcher looks at all processes every two seconds and tests them against the rules.
3. Agents set a chat id in every command they start, and child processes inherit it. That leads a costly process back to its
   chat, even when the shell that started it is gone.

The watcher stops by itself after 30 minutes without agent commands. Everything it writes is in `%USERPROFILE%\.featherload`.
Nothing leaves your PC. [What it reads and stores](SECURITY.md).

## What it cannot do

- Real work stays. Compiling, tests and your own programs were half the load in the recorded hour.
- Moving a browser to the graphics card uses card memory, about 175 MB each here.
- Software drawing and the card do not give identical pixels. Keep software drawing for tests that compare pictures.
- It only knows waste somebody wrote a rule for. The browser rule misses hidden browsers that have only
  `--enable-unsafe-swiftshader`, as 22 busy ones did in the recorded hour.
- When several helper agents share a chat, the note goes to whichever runs a command next. That may not be the one that caused it.
- A note arrives after a command ends, or with the next command. The first slow run is still paid for.
- It depends on the agent acting on the note. We have not compared it with simply adding a line to your agent instructions.
- On a PC at about 100% load, the end-to-end tests failed in 2 of 9 runs. We have not found the cause.
- If your settings file changes while Featherload is on, `off` writes it out again, and very long numbers in it can change.
- Tested in live chats with Claude Code only. For Codex, finding the chat was checked on live processes. For Codex and
  Antigravity, note delivery follows their documentation and is covered by tests, but no live chat has confirmed it.

## Works well with

[sccache](https://github.com/mozilla/sccache) for repeated compiles, [zclean](https://github.com/TheStack-ai/zclean) for processes
left behind by finished chats, and [ripgrep](https://github.com/BurntSushi/ripgrep) for searches.

MIT license.
