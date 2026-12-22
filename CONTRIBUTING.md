# Contributing

The most useful contribution is a **rule**: one small file that describes a wasteful process and the better way.
You do not need to know Rust for that.

## Add a rule

1. Copy a file in `rules/` and give it a name that says what is wrong, for example `tests-run-in-watch-mode.toml`.
2. Fill it in:

   | Field | Meaning |
   |---|---|
   | `title` | What is happening, in plain words |
   | `programs` | Executable names |
   | `args_all`, `args_none` | Text that must, or must not, be in the command line |
   | `args_any` | At least one of these texts must be in the command line |
   | `min_cpu_seconds`, `min_read_gb`, `min_minutes`, `min_threads` | Limits that must all be passed. At least one is required |
   | `show_launcher` | Name the script that started the process instead of the process |
   | `advice` | What the agent should do instead. Under 420 characters, because agents pay for every word |

3. Try it without building: put the file in `%USERPROFILE%\.featherload\rules` and run `featherload rules`.
4. Add the file to `BUILT_IN` in `src/rules.rs`, with a test that matches the bad command line and does not match a good one.
5. In the pull request, show **two measurements**: the processor time of the wasteful way and of the better way, on the same job,
   each run at least twice. A rule without numbers is not merged.

A rule should be right nearly every time. An agent that gets bad advice stops trusting good advice.

## Change the code

    cargo fmt
    cargo clippy --all-targets -- -D warnings
    cargo test

Three promises need to stay true, and the tests check most of them:

- Featherload never stops, slows or changes a process.
- The hook prints nothing and exits normally when anything goes wrong.
- The findings log holds no command lines, folders or chat ids.

Please keep real project names, paths and logs out of issues, tests and commits.
