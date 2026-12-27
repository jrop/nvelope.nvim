//! Prints a run, and counts what it prints in the same step, so the two always agree.
use super::worker::Event;
use colored::{Color, Colorize};
use std::io::Write;
use std::time::Instant;

/// A case that takes longer prints its time. It is what mocha takes for a slow test.
const SLOW_MS: f64 = 75.0;

struct Failure {
    name: String,
    message: String,
    output: String,
}

pub struct Report {
    started: Instant,
    passed: usize,
    pending: usize,
    failures: Vec<Failure>,
}

fn print(line: &str) {
    // A reader such as `head` may stop early, which is not an error of this program.
    let _ = writeln!(std::io::stdout(), "{line}");
}

impl Report {
    pub fn new() -> Report {
        Report { started: Instant::now(), passed: 0, pending: 0, failures: Vec::new() }
    }

    pub fn has_failed(&self) -> bool {
        !self.failures.is_empty()
    }

    /// What each failure says.
    pub fn messages(&self) -> Vec<&str> {
        self.failures.iter().map(|failure| &*failure.message).collect()
    }

    /// The time of a slow case. It compares the number that it prints.
    fn time(&self, ms: Option<f64>) -> String {
        match ms.map(f64::round).filter(|ms| *ms > SLOW_MS) {
            Some(ms) => format!(" {}", format!("({ms}ms)").dimmed()),
            None => String::new(),
        }
    }

    pub fn file(&self, path: &str) {
        print(&path.bold());
    }

    fn fail(&mut self, line: &str, failure: Failure) {
        print(&format!("  {} {line}", "✗".red()));
        self.failures.push(failure);
    }

    pub fn event(&mut self, path: &str, event: Event) {
        match event {
            Event::Pass { name, ms } => {
                self.passed += 1;
                print(&format!("  {} {name}{}", "✓".green(), self.time(Some(ms))));
            }
            Event::Pending { name } => {
                self.pending += 1;
                print(&format!("  {}", format!("- {name} (pending)").yellow()));
            }
            Event::Fail { name, message, ms, output } => {
                let line = format!("{name}{}", self.time(ms));
                self.fail(&line, Failure { name, message, output });
            }
            Event::LoadError { message } => {
                let failure = Failure { name: path.to_string(), message, output: String::new() };
                self.fail("(the file did not load)", failure);
            }
        }
    }

    /// The message of a failure, with the lines of its diff in color.
    fn message(&self, text: &str) -> String {
        let line = |line: &str| match line {
            "--- got" | "+++ want" => line.dimmed().to_string(),
            _ if line.starts_with("- ") => line.red().to_string(),
            _ if line.starts_with("+ ") => line.green().to_string(),
            _ => line.to_string(),
        };
        text.split('\n').map(line).collect::<Vec<_>>().join("\n")
    }

    /// Prints each failure in full, and the counts.
    pub fn summary(&self) {
        for Failure { name, message, output } in &self.failures {
            print(&format!("\n{}\n{}", format!("✗ {name}").red().bold(), self.message(message)));
            if !output.is_empty() {
                print(&format!("{}\n{output}", "output:".dimmed()));
            }
        }
        let count = |count: usize, word: &str, color: Color| {
            let text = format!("{count} {word}");
            if count > 0 { text.color(color) } else { text.normal() }
        };
        print(&format!(
            "\n{}, {}, {}{}",
            count(self.passed, "passed", Color::Green),
            count(self.failures.len(), "failed", Color::Red),
            count(self.pending, "pending", Color::Yellow),
            format!(" in {:.2}s", self.started.elapsed().as_secs_f64()).dimmed(),
        ));
    }
}
