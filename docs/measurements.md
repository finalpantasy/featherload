# Measurements

One PC: Windows 11, 32 threads, a high-end NVIDIA card, dozens of agent chats running at the same time. The PC stayed busy with
other work during every test, so times are noisy. Processor time is much less affected. Your numbers will differ.

## Where an hour of processor time went

A recorder logged the processor time of 67,419 processes in one hour. The PC was 97% busy. Our own tests, our own
searches and the recorder used 12% of that. They are left out of the shares below. This is one hour with a mix of work, not an average day.

| Kind of work | Share |
|---|---|
| The user's own programs, tools and tests | 35% |
| Compiling | 16% |
| **Hidden browsers drawing on the processor**, matched by the rule (8 processes, all from one game's test script) | **7.8%** |
| Hidden browsers with only `--enable-unsafe-swiftshader`, not matched by the rule (22 processes) | 2.9% |
| Agent programs | 8% |
| Node, of which 3.3% test workers and 2.9% type checks | 7% |
| Windows itself | 6% |
| **`grep` stuck on slow patterns** (2 processes, one of them nearly all of it) | **2.7%** |
| Shells and small tools (40,041 processes) | 3.0% |
| Other searches, of which **1.3%** very large ones (10 processes) | 2.1% |

The rest was smaller items and processes too short or too protected to read.

The rules matched the three bold numbers, about 12% together. That is an upper limit, not a saving: a note only helps later runs, and
only if the agent acts on it.

### Correction

Until December 22, 2026 this page said the rules covered 16%. Two things were wrong:

- Four of the `grep` runs were our own research and should have been left out.
- The browser row counted 22 processes that the rule does not match.

## Do agents act on the note?

The task was built around waste the rules know. Ten fresh Claude Sonnet agents got the same task: find the setting that gives a small browser game a certain score by running its
play-test. The task did not mention the test script, load or Featherload. Five ran with it on and five with it off, alternating.
Processor time covers every process working in that agent's folder. The wording of the note and some safety checks changed afterwards.
All ten finished the task correctly.

| | Off | On |
|---|---|---|
| Processor time per task, all processes | 977, 993, 799, 1320, 997 s | 313, 264, 303, 259, 339 s |
| Average | 1,017 s | 296 s |
| Script fixed | 0 of 5 | 5 of 5 |
| Time per task, average | 142 s | 127 s |
| Words written by the agent, average output tokens | 968 | 1,685 |

The time difference is within the noise. The extra tokens are paid once, when the agent fixes the script.

Before that, one agent got a task that said to change only one setting. It respected the limit, left the script alone, and
reported the fix instead.

## The same real tests, both ways

A copy of a real game's browser tests, four parts, run as written and with only the browser options changed.

| | Software drawing | Graphics card |
|---|---|---|
| Processor time | 585, 600, 578 s | 35, 36, 41 s |
| Time to finish | 126, 143, 135 s | 35, 39, and one failure at 110 s |
| Card memory | 0 | about 170-180 MB |
| Starting a small program meanwhile, median of four runs | 271, 543, 599, 1007 ms | 338, 363, 495, 315 ms |

One graphics card run failed. The likely reason is a flaw in the test: it starts looking for a short animation only after its click
has been handled. The animation lasts 40 frames. At 144 frames a second that is 0.28 seconds, and a busy PC can start looking later
than that. We saw delays of up to 0.2 seconds, but did not catch a miss as it happened. Software drawing is slower, which hides the
flaw. With the test changed to write down every state change, 3 of 3 card runs passed. Before that change the same part had also
passed 12 of 12 times on the card and 6 of 6 in software.

Those three later runs took 209-243 seconds, while the PC was completely full. So time to finish depends on what else is running, and only
the processor time is a firm result.

Program start times point towards a smoother PC, but the runs vary too much to claim it.

## What the tool costs

- Watcher: 0.7 processor-seconds per minute (0.01 threads), 5 MB of memory. 0.9 with the test worker trial on.
- Hook: 8 ms of processor time and 18 ms of waiting per command (median of 40).

## Not measured yet

- A full day on a real PC with and without it.
- Whether the trial note about test workers saves anything. Replaying the recorded hour, it would have spoken to 16 of 109 test runs.
- Live chats in Codex and Antigravity.
- Whether a line in the agent's instructions would work just as well.
- Why the end-to-end tests failed in 2 of 9 runs on a PC at about 100% load.
- Cards with little memory, and PCs without a graphics card.
