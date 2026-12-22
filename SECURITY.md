# Security

Featherload reads the command line of processes that match a rule and of the processes that started them. `featherload status` does
the same for the busiest processes. To find the chat it looks for four environment variables that hold chat ids (Claude Code, Codex,
Antigravity) and drops every other variable at once. For tools that belong to Git for Windows it asks Git's own `ps.exe` and
`cat.exe`, and only from the folder Git installs to. With the test worker trial on, or in `status`, it also reads the command line
of each `node.exe`. It sends nothing over the network.

A note for a chat names the program, the script it runs and that script's folder, never the rest of the command line. The note file is deleted when
the chat collects it, or after about 30 minutes while the watcher runs. Old notes are never
handed over. A log of findings (`found.jsonl`) keeps the rule, the program name and the cost,
without command lines, folders or chat ids.

`featherload on` adds one hook to the settings file of each agent it finds and keeps a backup next to it. `featherload off`
removes the hook. If you changed the settings in between, your changes and the backup both stay. The backup can hold keys, so delete
it when you no longer need it.

Please report problems through GitHub's private vulnerability reporting on this repository.
