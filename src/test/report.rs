//! Prints a run, and counts what it prints in the same step, so the two always agree.
use super::worker::Event;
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
    has_color: bool,
    started: Instant,
    passed: usize,
    pending: usize,
    failures: Vec<Failure>,
}

const BOLD: &str = "1";
const DIM: &str = "2";
const RED: &str = "31";
const GREEN: &str = "32";
const YELLOW: &str = "33";

fn print(line: &str) {
    // A reader such as `head` may stop early, which is not an error of this program.
    let _ = writeln!(std::io::stdout(), "{line}");
}

impl Report {
    pub fn new(has_color: bool) -> Report {
        Report { has_color, started: Instant::now(), passed: 0, pending: 0, failures: Vec::new() }
    }

    pub fn has_failed(&self) -> bool {
        !self.failures.is_empty()
    }

    /// What each failure says.
    pub fn messages(&self) -> Vec<&str> {
        self.failures.iter().map(|failure| &*failure.message).collect()
    }

    fn paint(&self, style: &str, text: &str) -> String {
        if self.has_color { format!("\x1b[{style}m{text}\x1b[0m") } else { text.to_string() }
    }

    /// The time of a slow case. It compares the number that it prints.
    fn time(&self, ms: Option<f64>) -> String {
        match ms.map(f64::round).filter(|ms| *ms > SLOW_MS) {
            Some(ms) => format!(" {}", self.paint(DIM, &format!("({ms}ms)"))),
            None => String::new(),
        }
    }

    pub fn file(&self, path: &str) {
        print(&self.paint(BOLD, path));
    }

    fn fail(&mut self, line: &str, failure: Failure) {
        print(&format!("  {} {line}", self.paint(RED, "✗")));
        self.failures.push(failure);
    }

    pub fn event(&mut self, path: &str, event: Event) {
        match event {
            Event::Pass { name, ms } => {
                self.passed += 1;
                print(&format!("  {} {name}{}", self.paint(GREEN, "✓"), self.time(Some(ms))));
            }
            Event::Pending { name } => {
                self.pending += 1;
                print(&format!("  {}", self.paint(YELLOW, &format!("- {name} (pending)"))));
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
            "--- got" | "+++ want" => self.paint(DIM, line),
            _ if line.starts_with("- ") => self.paint(RED, line),
            _ if line.starts_with("+ ") => self.paint(GREEN, line),
            _ => line.to_string(),
        };
        text.split('\n').map(line).collect::<Vec<_>>().join("\n")
    }

    /// Prints each failure in full, and the counts.
    pub fn summary(&self) {
        for Failure { name, message, output } in &self.failures {
            print(&format!("\n{}\n{}", self.paint(RED, &self.paint(BOLD, &format!("✗ {name}"))), self.message(message)));
            if !output.is_empty() {
                print(&format!("{}\n{output}", self.paint(DIM, "output:")));
            }
        }
        let count = |count: usize, word: &str, style: &str| {
            let text = format!("{count} {word}");
            if count > 0 { self.paint(style, &text) } else { text }
        };
        print(&format!(
            "\n{}, {}, {}{}",
            count(self.passed, "passed", GREEN),
            count(self.failures.len(), "failed", RED),
            count(self.pending, "pending", YELLOW),
            self.paint(DIM, &format!(" in {:.2}s", self.started.elapsed().as_secs_f64())),
        ));
    }
}
