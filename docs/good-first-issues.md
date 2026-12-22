# Good first issues

Ready to be opened as GitHub issues. Each one stands alone.

1. **Rule: Playwright's own headless shell.** It draws in software by default. Find a command-line test that tells it
   apart from a browser that shows no 3D, and measure both ways.
2. **Rule: test runner left in watch mode** (`vitest`, `jest --watch`) that nobody reads.
3. **Rule: PowerShell loops over `Get-CimInstance Win32_Process`.** Each call makes Windows collect every process.
   Measure it against `Get-Process`.
4. **`featherload status --json`** for people who want to draw their own graphs.
5. **Count what a note saved.** After a note, compare the next run of the same script and add the difference to the log.
6. **Linux support.** `src/sys.rs` is the only file with Windows calls; `/proc` offers the same facts.
7. **macOS support.** Same, with `libproc`. Reading another process's environment needs research first.
8. **Installers**: `winget` and `scoop` manifests.
9. **More agents**: Gemini CLI, Cursor, OpenCode. Needed for each: the variable with the chat id, and a hook that can add text.
10. **Rule tester**: `featherload try rule.toml` shows which running processes would match right now.
11. **Measure the test worker note.** Run the same suites with and without `--test-concurrency=4` on a busy PC. If it helps, turn the
   note on by default.
