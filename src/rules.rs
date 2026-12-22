//! Rules are small TOML files: what a wasteful process looks like, and what to tell the agent.

use crate::sys::Proc;
use serde::Deserialize;
use std::path::Path;

#[derive(Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    /// File name without `.toml`.
    #[serde(skip)]
    pub id: String,
    pub title: String,
    /// Executable names, compared without case.
    pub programs: Vec<String>,
    /// Every one of these must appear in the command line.
    #[serde(default)]
    pub args_all: Vec<String>,
    /// At least one of these must appear, when the list is given.
    #[serde(default)]
    pub args_any: Vec<String>,
    /// None of these may appear in the command line.
    #[serde(default)]
    pub args_none: Vec<String>,
    /// Processor time the process must have used before anyone is told.
    #[serde(default)]
    pub min_cpu_seconds: f64,
    /// Data the process must have read.
    #[serde(default)]
    pub min_read_gb: f64,
    /// How long the process must have been running.
    #[serde(default)]
    pub min_minutes: f64,
    /// Threads kept busy on average since the last look.
    #[serde(default)]
    pub min_threads: f64,
    /// Name the program that launched it instead of the process itself. Useful for browsers.
    #[serde(default)]
    pub show_launcher: bool,
    pub advice: String,
}

const BUILT_IN: &[(&str, &str)] = &[
    (
        "browser-draws-on-processor",
        include_str!("../rules/browser-draws-on-processor.toml"),
    ),
    ("slow-grep-pattern", include_str!("../rules/slow-grep-pattern.toml")),
    ("huge-search", include_str!("../rules/huge-search.toml")),
];

impl Rule {
    pub fn parse(id: &str, text: &str) -> Result<Rule, String> {
        let mut r: Rule = toml::from_str(text).map_err(|e| format!("{id}: {e}"))?;
        r.id = id.to_string();
        if r.programs.is_empty() {
            return Err(format!("{id}: programs is empty"));
        }
        if r.min_cpu_seconds <= 0.0 && r.min_read_gb <= 0.0 && r.min_minutes <= 0.0 && r.min_threads <= 0.0 {
            return Err(format!(
                "{id}: needs at least one min_ value, or it would report every launch"
            ));
        }
        Ok(r)
    }

    /// The cheap part of the test: name and counters, no command line needed.
    pub fn numbers_match(&self, p: &Proc, threads: f64, now: u64) -> bool {
        self.programs.iter().any(|n| n.eq_ignore_ascii_case(&p.name))
            && p.cpu_seconds() >= self.min_cpu_seconds
            && p.read_bytes as f64 >= self.min_read_gb * 1e9
            && p.age_seconds(now) >= self.min_minutes * 60.0
            && threads >= self.min_threads
    }

    pub fn args_match(&self, command: &str) -> bool {
        let c = command.to_lowercase();
        self.args_all.iter().all(|a| c.contains(&a.to_lowercase()))
            && (self.args_any.is_empty() || self.args_any.iter().any(|a| c.contains(&a.to_lowercase())))
            && !self.args_none.iter().any(|a| c.contains(&a.to_lowercase()))
    }
}

/// Order matters: the first rule that fits a process is the only one that speaks.
/// Built-in rules plus the user's own. A user file with the same name replaces the built-in one.
/// An empty file switches the rule off.
pub fn load(user_dir: &Path) -> (Vec<Rule>, Vec<String>) {
    let mut texts: Vec<(String, String)> = BUILT_IN.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
    if let Ok(dir) = std::fs::read_dir(user_dir) {
        for path in dir
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "toml"))
        {
            let id = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            texts.retain(|(i, _)| *i != id);
            texts.push((id, text));
        }
    }
    let (mut rules, mut errors) = (vec![], vec![]);
    for (id, text) in texts.iter().filter(|(_, t)| !t.trim().is_empty()) {
        match Rule::parse(id, text) {
            Ok(r) => rules.push(r),
            Err(e) => errors.push(e),
        }
    }
    (rules, errors)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_rules_parse() {
        for (id, text) in BUILT_IN {
            let r = Rule::parse(id, text).unwrap();
            assert!(
                r.advice.len() < 420,
                "{id}: advice costs the agent tokens, keep it short"
            );
        }
    }

    #[test]
    fn software_browser_matches_only_software_drawing() {
        let r = Rule::parse(BUILT_IN[0].0, BUILT_IN[0].1).unwrap();
        assert!(r.args_match("msedge.exe --type=gpu-process --headless=new --use-angle=swiftshader"));
        assert!(!r.args_match("msedge.exe --type=gpu-process --headless=new --use-angle=d3d11"));
        assert!(!r.args_match("msedge.exe --type=renderer --use-angle=swiftshader"));
        assert!(!r.args_match("msedge.exe --type=gpu-process --use-angle=d3d11 --enable-unsafe-swiftshader"));
    }

    #[test]
    fn slow_grep_needs_a_counted_dot_and_not_a_file_list() {
        let r = Rule::parse(BUILT_IN[1].0, BUILT_IN[1].1).unwrap();
        assert!(r.args_match("grep.exe -aoE .{0,150}word.{0,150} big.bin"));
        assert!(!r.args_match("grep.exe -r word --include=*.{js,ts}"));
    }

    #[test]
    fn a_rule_without_a_limit_is_refused() {
        assert!(Rule::parse("x", "title='a'\nprograms=['a.exe']\nadvice='b'").is_err());
        assert!(Rule::parse("x", "title='a'\nprograms=['a.exe']\nadvice='b'\nmin_cpu_secs=3").is_err());
    }
}
