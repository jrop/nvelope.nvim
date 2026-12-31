//! `nvl test`, from the outside: each test writes a small project with specs and runs them.
use super::*;

/// What every spec starts with. It has 6 lines.
const HEADER: &str = "\
local Test = require 'nvl.test'
local describe, it, pending = Test.describe, Test.it, Test.pending
local before_all, after_all = Test.before_all, Test.after_all
local before_each, after_each = Test.before_each, Test.after_each
local assert = Test.assert
local function sleep(ms) local t = os.clock() while os.clock() - t < ms / 1000 do end end
";

/// A project that runs in plain LuaJIT. Each file in `spec/` gets the header.
fn project(files: &[(&str, &str)]) -> Project {
    let project = Project::new(&[]);
    for (path, text) in files {
        let header = if path.starts_with("spec/") { HEADER } else { "" };
        project.write(path, &format!("{header}{text}"));
    }
    project
}

fn neovim_project(files: &[(&str, &str)]) -> Project {
    let project = project(files);
    project.write("nvelope.json", r#"{ "name": "myplug", "libs": ["neovim"] }"#);
    project
}

/// Runs the specs, and returns the exit status and the report.
#[track_caller]
fn test(project: &Project, options: &[&str]) -> (i32, String) {
    let output = project.nvl(&[&["test"], options].concat());
    assert_eq!(output.stderr, "", "{output:#?}");
    (output.code.unwrap(), output.stdout)
}

#[track_caller]
fn passes(project: &Project, options: &[&str]) -> String {
    let (code, out) = test(project, options);
    assert_eq!(code, 0, "{out}");
    out
}

#[track_caller]
fn fails(project: &Project, options: &[&str]) -> String {
    let (code, out) = test(project, options);
    assert_eq!(code, 1, "{out}");
    out
}

#[track_caller]
fn lacks(text: &str, part: &str) {
    assert!(!text.contains(part), "there is {part:?} in:\n{text}");
}

/// The report without what differs from run to run: the times.
fn without_times(out: &str) -> String {
    let is_time = |word: &str| word.trim_start_matches('(').starts_with(|char: char| char.is_ascii_digit());
    let mut kept = Vec::new();
    for line in out.lines() {
        let line = match line.rsplit_once(' ') {
            Some((start, end)) if end.ends_with("ms)") && is_time(end) => start,
            Some((start, end)) if end.ends_with('s') && is_time(end) => start,
            _ => line,
        };
        kept.push(line);
    }
    kept.join("\n")
}

// ----------------------------------------------------------------------------
// The runner
// ----------------------------------------------------------------------------

#[test]
fn reports_passing_failing_and_pending_cases_and_exits_1_on_a_failure() {
    let project = project(&[(
        "spec/math_spec.lua",
        "\
describe('math', function()
  it('adds', function() assert.equal(1 + 1, 2) end)
  it('fails', function() assert.deep_equal({ 'a' }, { 'b' }) end)
  pending('later')
end)
",
    )]);
    let out = fails(&project, &[]);
    contains(&out, "  ✓ math adds\n  ✗ math fails\n  - math later (pending)\n");
    contains(&out, "- \"a\"\n+ \"b\"");
    contains(&out, "1 passed, 1 failed, 1 pending");
}

#[test]
fn prints_the_time_of_a_case_slower_than_75_ms_beside_its_name() {
    let project = project(&[(
        "spec/time_spec.lua",
        "\
it('fast', function() end)
it('slow', function() sleep(100) end)
it('slow and failing', function() sleep(100) error 'late' end)
",
    )]);
    let out = fails(&project, &[]);
    contains(&out, "  ✓ fast\n");
    contains(&out, "  ✓ slow (");
    contains(&out, "  ✗ slow and failing (");
    contains(&fails(&project, &["--color"]), " slow \x1b[2m(");
}

#[test]
fn runs_before_each_from_the_outer_scope_in_and_after_each_from_the_inner_scope_out() {
    let project = project(&[(
        "spec/hooks_spec.lua",
        "\
local log = {}
local function note(entry) return function() table.insert(log, entry) end end
describe('outer', function()
  before_each(note 'before outer')
  after_each(note 'after outer')
  describe('inner', function()
    before_each(note 'before inner')
    after_each(note 'after inner')
    it('fails', function() error 'boom' end)
  end)
  it('saw the hooks', function()
    assert.deep_equal(log, {
      'before outer', 'before inner', 'after inner', 'after outer', 'before outer',
    })
  end)
end)
",
    )]);
    contains(&fails(&project, &[]), "  ✗ outer inner fails\n  ✓ outer saw the hooks\n");
}

#[test]
fn skips_a_case_whose_before_each_fails_and_still_runs_its_after_each() {
    let project = project(&[(
        "spec/hooks_spec.lua",
        "\
local log = {}
describe('setup', function()
  before_each(function() error 'setup broke' end)
  after_each(function() table.insert(log, 'after') end)
  it('never runs', function() table.insert(log, 'case') end)
end)
it('checks the log', function() assert.deep_equal(log, { 'after' }) end)
",
    )]);
    let out = fails(&project, &[]);
    contains(&out, "  ✗ setup never runs\n  ✓ checks the log\n");
    contains(&out, "setup broke");
}

#[test]
fn runs_before_all_and_after_all_once_for_a_scope_around_its_nested_cases() {
    let project = project(&[(
        "spec/all_spec.lua",
        "\
local log = {}
local function note(entry) return function() table.insert(log, entry) end end
describe('outer', function()
  before_all(note 'before_all outer')
  after_all(note 'after_all outer')
  before_each(note 'before_each outer')
  it('one', note 'one')
  describe('inner', function()
    before_all(note 'before_all inner')
    after_all(note 'after_all inner')
    it('two', note 'two')
    it('three', note 'three')
  end)
end)
it('saw the hooks', function()
  assert.deep_equal(log, {
    'before_all outer',
    'before_each outer', 'one',
    'before_all inner',
    'before_each outer', 'two',
    'before_each outer', 'three',
    'after_all inner',
    'after_all outer',
  })
end)
",
    )]);
    passes(&project, &[]);
}

#[test]
fn fails_every_case_of_a_scope_whose_before_all_fails_and_still_runs_after_all() {
    let project = project(&[(
        "spec/all_spec.lua",
        "\
local log = {}
describe('db', function()
  before_all(function() error 'no connection' end)
  after_all(function() table.insert(log, 'after_all') end)
  it('reads', function() table.insert(log, 'reads') end)
  it('writes', function() table.insert(log, 'writes') end)
  pending('migrates')
end)
it('checks the log', function() assert.deep_equal(log, { 'after_all' }) end)
",
    )]);
    let out = fails(&project, &[]);
    // A pending case never runs, so the failed setup does not fail it.
    contains(&out, "  ✗ db reads\n  ✗ db writes\n  - db migrates (pending)\n  ✓ checks the log\n");
    contains(&out, "before_all in db failed:\n");
    contains(&out, "no connection");
}

#[test]
fn reports_a_failing_after_all_under_its_scope() {
    let project = project(&[(
        "spec/all_spec.lua",
        "\
describe('db', function()
  after_all(function() error 'cleanup broke' end)
  it('reads', function() end)
end)
",
    )]);
    let out = fails(&project, &[]);
    contains(&out, "  ✓ db reads\n  ✗ db (after_all)\n");
    contains(&out, "cleanup broke");
}

#[test]
fn skips_the_all_hooks_of_a_scope_that_the_filter_leaves_empty() {
    let project = project(&[(
        "spec/all_spec.lua",
        "\
describe('skipped', function()
  before_all(function() error 'must not run' end)
  it('other', function() end)
end)
it('chosen', function() end)
",
    )]);
    contains(&passes(&project, &["--filter", "chosen"]), "1 passed, 0 failed, 0 pending");
}

#[test]
fn reports_a_file_that_does_not_load_and_runs_the_other_files() {
    let project = project(&[
        ("spec/broken_spec.lua", "this is not lua ("),
        ("spec/collect_spec.lua", "describe('broken', function() error 'collect broke' end)"),
        ("spec/ok_spec.lua", "it('still runs', function() end)"),
    ]);
    let out = fails(&project, &[]);
    contains(&out, "spec/broken_spec.lua\n  ✗ (the file did not load)\n");
    contains(&out, "spec/collect_spec.lua\n  ✗ (the file did not load)\n");
    contains(&out, "collect broke");
    contains(&out, "  ✓ still runs\n");
    contains(&out, "1 passed, 2 failed, 0 pending");
}

#[test]
fn prints_the_frames_of_the_project_in_a_traceback_and_not_its_own() {
    let project = project(&[
        (
            "spec/assert_spec.lua",
            "\
local function helper(x)
  assert.equal(x, 2)
end
it('asserts', function()
  helper(1)
end)
",
        ),
        (
            "spec/collect_spec.lua",
            "\
local function helper()
  error 'collect broke'
end
describe('broken', function()
  helper()
end)
",
        ),
        (
            "spec/index_spec.lua",
            "\
local function index(t)
  return t.x
end
it('indexes', function() return index(nil) end)
",
        ),
    ]);
    for options in [&[][..], &["--isolate", "case"]] {
        let out = fails(&project, options);
        contains(
            &out,
            "stack traceback:\n\tspec/assert_spec.lua:8: in function 'helper'\n\
             \tspec/assert_spec.lua:11: in function <spec/assert_spec.lua:10>\n\n",
        );
        contains(
            &out,
            "stack traceback:\n\tspec/collect_spec.lua:8: in function 'helper'\n\
             \tspec/collect_spec.lua:11: in function 'fn'\n\tspec/collect_spec.lua:10: in main chunk\n\n",
        );
        contains(
            &out,
            "attempt to index local 't' (a nil value)\nstack traceback:\n\
             \tspec/index_spec.lua:8: in function <spec/index_spec.lua:7>\n\n",
        );
    }
}

#[test]
fn shares_a_module_of_the_project_between_a_file_and_its_cases() {
    let project = project(&[
        ("lua/counter.lua", "return {}"),
        (
            "spec/a_spec.lua",
            "\
local counter = require 'counter'
it('sees the same instance', function() assert.equal(require 'counter', counter) end)
",
        ),
    ]);
    passes(&project, &[]);
}

#[test]
fn rejects_a_case_without_a_function_and_one_that_is_declared_while_a_case_runs() {
    let project = project(&[
        ("spec/a_spec.lua", "it('has no body')"),
        ("spec/b_spec.lua", "it('outer', function()\n  it('inner', function() end)\nend)"),
    ]);
    let out = fails(&project, &[]);
    contains(&out, "spec/a_spec.lua:7: it: \"has no body\" needs a function; use pending");
    contains(&out, "spec/b_spec.lua:8: it: a spec file declares its cases while it loads");
}

// ----------------------------------------------------------------------------
// The command line
// ----------------------------------------------------------------------------

fn two_files() -> Project {
    project(&[
        ("spec/a_spec.lua", "it('alpha one', function() end)\nit('beta', function() end)"),
        ("spec/sub/b_spec.lua", "it('alpha two', function() end)"),
        ("spec/helper.lua", "error 'not a spec'"),
    ])
}

#[test]
fn runs_the_specs_that_the_paths_the_globs_and_the_filter_name() {
    let project = two_files();
    let passed = |count: usize, options: &[&str]| {
        contains(&passes(&project, options), &format!("\n{count} passed, 0 failed, 0 pending"));
    };
    passed(3, &[]);
    passed(3, &["spec"]);
    passed(3, &["./spec/", "spec/a_spec.lua"]);
    passed(1, &["spec/sub/b_spec.lua"]);
    passed(2, &["spec/*_spec.lua"]);
    passed(3, &["spec/**/*_spec.lua"]);
    passed(3, &["."]);
    passed(2, &["spec", "--exclude", "spec/sub/**"]);
    passed(2, &["--filter", "alpha"]);
}

#[test]
fn exits_1_when_no_file_matches_or_an_option_is_wrong() {
    let project = two_files();
    let fails = |options: &[&str], message| project.nvl(&[&["test"], options].concat()).fails(message);
    fails(&["nowhere/*_spec.lua"], "no spec files matched nowhere/*_spec.lua");
    fails(&["spec/["], "invalid glob \"spec/[\"");
    fails(&["--bogus"], "--bogus");
    fails(&["--isolate", "scope"], "--isolate");
    fails(&["-j", "0"], "--jobs");
    fails(&["-j", "1.5"], "--jobs");
    fails(&["--timeout", "0"], "--timeout");
    fails(&["--host", "no-such-program -l"], "cannot run no-such-program");
}

#[test]
fn colors_the_report_only_when_asked_or_in_a_terminal() {
    let project = project(&[(
        "spec/color_spec.lua",
        "\
it('passes', function() end)
it('fails', function() assert.deep_equal({ 'a' }, { 'b' }) end)
pending('later')
",
    )]);
    lacks(&fails(&project, &[]), "\x1b[");
    let out = fails(&project, &["--color"]);
    contains(&out, "\x1b[32m✓\x1b[0m passes");
    contains(&out, "\x1b[31m✗\x1b[0m fails");
    contains(&out, "\x1b[33m- later (pending)\x1b[0m");
    contains(&out, "\x1b[31m- \"a\"\x1b[0m\n\x1b[32m+ \"b\"\x1b[0m");
    contains(&out, "\x1b[31m1 failed\x1b[0m");
}

// ----------------------------------------------------------------------------
// Processes
// ----------------------------------------------------------------------------

#[test]
fn reports_the_same_for_each_unit_and_number_of_processes() {
    let project = project(&[
        (
            "spec/a_spec.lua",
            "\
describe('math', function()
  it('adds', function() assert.equal(1 + 1, 2) end)
  it('fails', function() assert.deep_equal({ 'a' }, { 'b' }) end)
  pending('later')
end)
describe('db', function()
  after_all(function() error 'cleanup broke' end)
  it('reads', function() end)
end)
describe('setup', function()
  before_all(function() error 'no connection' end)
  it('writes', function() end)
end)
",
        ),
        ("spec/b_spec.lua", "it('passes', function() end)"),
        ("spec/broken_spec.lua", "this is not lua ("),
        ("spec/empty_spec.lua", ""),
    ]);
    let one = without_times(&fails(&project, &["-j", "1"]));
    for options in [&[][..], &["--isolate", "case"], &["--isolate", "case", "-j", "1"]] {
        assert_eq!(without_times(&fails(&project, options)), one, "{options:?}");
    }
}

#[test]
fn prints_the_files_in_order_when_a_later_one_ends_first() {
    let project = project(&[
        ("spec/a_spec.lua", "it('slow', function() sleep(300) end)"),
        ("spec/b_spec.lua", "it('fast', function() end)"),
    ]);
    let out = without_times(&passes(&project, &["-j", "2"]));
    assert!(out.starts_with("spec/a_spec.lua\n  ✓ slow\nspec/b_spec.lua\n  ✓ fast\n"), "{out}");
}

#[test]
fn runs_each_file_or_each_case_in_a_fresh_process() {
    let project = project(&[
        (
            "spec/a_spec.lua",
            "\
it('sets', function() _G.seen = true end)
it('sees nothing', function() assert.is_nil(_G.seen) end)
",
        ),
        ("spec/b_spec.lua", "it('sees nothing either', function() assert.is_nil(_G.seen) end)"),
    ]);
    contains(&fails(&project, &["-j", "1"]), "2 passed, 1 failed");
    contains(&passes(&project, &["--isolate", "case"]), "3 passed, 0 failed");
}

#[test]
fn lists_a_file_that_the_filter_leaves_empty() {
    let project = project(&[
        ("spec/a_spec.lua", "it('chosen', function() end)\nit('other', error)"),
        ("spec/b_spec.lua", "it('also other', error)"),
    ]);
    let out = passes(&project, &["--isolate", "case", "--filter", "chosen"]);
    contains(&out, "spec/a_spec.lua\n  ✓ chosen\nspec/b_spec.lua\n\n1 passed, 0 failed, 0 pending");
}

const CRASH: &str = "require('ffi').cast('int *', 0)[0] = 1";

/// How a report describes a worker that crashed.
const CRASHED: &str = if cfg!(unix) { "the worker was killed by signal" } else { "the worker exited with code" };

#[test]
fn fails_the_case_that_a_worker_crashes_in_with_its_output_and_the_cases_after_it() {
    let project = project(&[(
        "spec/crash_spec.lua",
        &format!(
            "\
it('passes quietly', function() print 'not shown' end)
it('crashes', function()
  io.stdout:write 'about to crash\\n'
  io.stdout:flush()
  {CRASH}
end)
it('never runs', function() end)
"
        ),
    )]);
    let out = fails(&project, &[]);
    contains(&out, "  ✓ passes quietly\n  ✗ crashes\n  ✗ never runs\n");
    contains(&out, &format!("✗ crashes\n{CRASHED} "));
    contains(&out, "\noutput:\nabout to crash");
    contains(&out, &format!("✗ never runs\ndid not run: {CRASHED} "));
    lacks(&out, "not shown");
}

#[test]
fn fails_the_cases_that_a_worker_never_reached_when_it_dies_outside_a_case() {
    let project = project(&[(
        "spec/setup_spec.lua",
        &format!(
            "\
describe('db', function()
  before_all(function() {CRASH} end)
  it('reads', function() end)
  it('writes', function() end)
end)
"
        ),
    )]);
    let out = fails(&project, &[]);
    contains(&out, "  ✗ spec/setup_spec.lua\n  ✗ db reads\n  ✗ db writes\n");
    contains(&out, &format!("✗ db reads\ndid not run: {CRASHED} "));
}

#[test]
fn shows_the_output_of_a_failing_case_and_only_of_that_case() {
    let project = project(&[(
        "spec/out_spec.lua",
        "\
it('passes', function() print 'quiet' end)
it('fails', function()
  print 'first'
  io.stdout:write 'second\\n'
  io.stdout:flush()
  io.stderr:write 'third\\n'
  error 'boom'
end)
",
    )]);
    let out = fails(&project, &[]).replace("\r\n", "\n");
    contains(&out, "boom");
    contains(&out, "output:\nfirst\nsecond\nthird\n");
    lacks(&out, "quiet");
}

fn project_that_exits() -> Project {
    project(&[("spec/exit_spec.lua", "os.exit(0)")])
}

#[test]
fn fails_a_case_that_exits_the_worker_instead_of_passing_silently() {
    let project = project(&[(
        "spec/exit_spec.lua",
        "it('exits', function() os.exit(0) end)\nit('never runs', function() end)",
    )]);
    let out = fails(&project, &[]);
    contains(&out, "  ✗ exits\n  ✗ never runs\n");
    contains(&out, "✗ exits\nthe worker exited with code 0\n");

    let project = project_that_exits();
    contains(&fails(&project, &[]), "✗ spec/exit_spec.lua\nthe worker exited with code 0\n");
}

#[test]
fn stops_a_worker_that_reports_nothing_for_the_timeout() {
    let project = project(&[(
        "spec/hang_spec.lua",
        "\
it('is slow, but within the timeout', function() sleep(100) end)
it('hangs', function() while true do end end)
it('never runs', function() end)
",
    )]);
    let out = without_times(&fails(&project, &["--timeout", "1000"]));
    contains(&out, "  ✓ is slow, but within the timeout\n  ✗ hangs\n  ✗ never runs\n");
    contains(&out, "✗ hangs\ntimed out: the worker wrote nothing for 1000 ms\n");
    contains(&out, "✗ never runs\ndid not run: timed out: the worker wrote nothing for 1000 ms");
}

#[test]
fn reports_a_file_that_fails_to_load_only_the_second_time() {
    let project = project(&[(
        "spec/late_spec.lua",
        "\
local again = io.open 'loaded' ~= nil
assert(io.open('loaded', 'w')):close()
if again then error 'broke on the second load' end
it('passes', function() end)
it('is second', function() end)
",
    )]);
    let out = fails(&project, &["--isolate", "case"]);
    contains(&out, "  ✓ passes\n  ✗ (the file did not load)\n  ✗ is second\n");
    contains(&out, "broke on the second load");
    contains(&out, "✗ is second\ndid not run: the file did not load\n");
}

#[cfg(unix)]
mod leaks {
    use super::*;
    use std::time::{Duration, Instant};

    /// Whether the process ends soon. One that ended keeps its id until its parent has read
    /// its status, so this waits a little.
    fn ends(pid: &str) -> bool {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            if finish(Command::new("ps").args(["-o", "stat=", "-p", pid])).stdout.trim_start().is_empty() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        finish(Command::new("kill").args(["-9", pid]));
        false
    }

    #[test]
    fn stops_what_a_worker_started_when_the_worker_ends() {
        let project = project(&[(
            "spec/leak_spec.lua",
            "it('leaks a process', function() os.execute 'sleep 60 & echo $! > leaked.pid' end)",
        )]);
        passes(&project, &[]);
        assert!(ends(project.read("leaked.pid").trim()), "the leaked process outlived its worker");
    }

    #[test]
    fn stops_its_workers_when_a_signal_stops_it() {
        let project = project(&[(
            "spec/hang_spec.lua",
            "\
it('hangs', function()
  os.execute 'echo $PPID > pid && mv pid worker.pid'
  while true do end
end)
",
        )]);
        let mut run = project.nvl_command(&["test"]).stdout(Stdio::null()).spawn().unwrap();
        let start = Instant::now();
        while !project.has("worker.pid") {
            assert!(start.elapsed() < Duration::from_secs(20), "the worker never started");
            std::thread::sleep(Duration::from_millis(20));
        }
        finish(Command::new("kill").arg(run.id().to_string())).ok();
        assert_eq!(run.wait().unwrap().code(), Some(1));
        assert!(ends(project.read("worker.pid").trim()), "the worker outlived the run");
    }
}

// ----------------------------------------------------------------------------
// Hosts
// ----------------------------------------------------------------------------

#[test]
fn runs_a_project_with_the_neovim_library_in_neovim_and_another_one_in_plain_luajit() {
    let is_neovim = "it('passes', function() assert.ok(vim) end)";
    passes(&neovim_project(&[("spec/a_spec.lua", is_neovim)]), &[]);
    let plain = project(&[("spec/a_spec.lua", is_neovim)]);
    fails(&plain, &[]);
    passes(&plain, &["--host", "nvim --clean -l"]);
}

#[test]
fn hides_the_session_of_the_person_from_the_specs_and_from_a_neovim_that_they_start() {
    let session = [
        ("SSH_CLIENT", "10.0.0.1 1 22"),
        ("SSH_CONNECTION", "10.0.0.1 1 10.0.0.2 22"),
        ("SSH_TTY", "/dev/pts/0"),
        ("TMUX", "/tmp/tmux-1/default,1,0"),
        ("TMUX_PANE", "%1"),
        ("TERM", "tmux-256color"),
        ("COLORTERM", "truecolor"),
        ("TERM_PROGRAM", "tmux"),
        ("TERM_PROGRAM_VERSION", "3.8"),
        ("NVIM", "/run/nvim.1.0"),
        ("NVIM_APPNAME", "mine"),
        ("NVIM_LISTEN_ADDRESS", "/run/nvim.2.0"),
        ("WEZTERM_EXECUTABLE", "/usr/bin/wezterm"),
    ];
    let names = session.map(|(name, _)| format!("'{name}'")).join(", ");
    let spec = format!(
        "local Nvim = require('nvl.test.neovim').Nvim
        local function seen(names)
          return vim.tbl_filter(function(name) return vim.env[name] ~= nil end, names)
        end
        it('has only what the project set', function()
          assert.deep_equal(seen {{ 'OF_THE_PROJECT', {names} }}, {{ 'OF_THE_PROJECT' }})
        end)
        it('starts a Neovim that has only that', function()
          local nv = Nvim.start {{ columns = 40, rows = 5 }}
          -- Neovim itself sets NVIM for what it starts.
          local set = nv:run(function(names)
            return vim.tbl_filter(function(name) return vim.env[name] ~= nil and name ~= 'NVIM' end, names)
          end, {{ 'OF_THE_PROJECT', {names} }})
          local status = nv:screen()[4]
          nv:stop()
          assert.deep_equal(set, {{ 'OF_THE_PROJECT' }})
          assert.matches(status, '^%[No Name%]')
        end)
        it('can set one itself', function()
          vim.env.TMUX = 'mine'
          local nv = Nvim.start()
          local tmux = nv:run(function() return vim.env.TMUX end)
          nv:stop()
          assert.equal(tmux, 'mine')
        end)"
    );
    let project = neovim_project(&[("spec/a_spec.lua", &spec)]);
    let output = finish(project.nvl_command(&["test"]).envs(session).env("OF_THE_PROJECT", "yes"));
    assert_eq!(output.code, Some(0), "{output:#?}");
}

#[test]
fn stops_with_a_hint_to_install_when_a_vendored_dependency_is_missing() {
    let project = two_files();
    let dep = r#"{ "name": "a", "dev_dependencies": { "dep": { "repo": "a/dep", "ref": "v1", "entry": "dep" } } }"#;
    project.write("nvelope.json", dep);
    project.nvl(&["test"]).fails("not installed: dep; run `nvl install`");
}

#[cfg(unix)]
#[test]
fn runs_the_specs_on_each_listed_neovim_and_names_every_one_that_fails() {
    use super::releases::{Releases, release};
    let releases = Releases::new(&[release("v0.10.4"), release("v0.11.7")]);
    let project = project(&[("spec/a_spec.lua", "it('never runs', function() end)")]);
    // The made-up Neovim prints its name and its arguments, and runs nothing.
    let mut command = project.nvl_command(&["test", "--neovim", "0.10.4,0.11.7"]);
    let output = finish(releases.serve(&mut command));
    assert_eq!(output.code, Some(1), "{output:#?}");
    contains(&output.stdout, "--- Neovim 0.10.4\nspec/a_spec.lua\n");
    contains(&output.stdout, "output:\nnvim v0.10.4 --clean -l ");
    contains(&output.stdout, "--- Neovim 0.11.7\nspec/a_spec.lua\n");
    contains(&output.stdout, "output:\nnvim v0.11.7 --clean -l ");
    assert_eq!(output.stderr, "nvl: test failed on Neovim 0.10.4, 0.11.7\n");
}

#[test]
fn runs_in_nvl_when_no_library_names_a_host() {
    let source = "local M = {}\nfunction M.has_vim() return vim ~= nil end\nreturn M\n";
    let spec = "it('has no host', function() assert.equal(require('myplug').has_vim(), false) end)";
    let project = project(&[("lua/myplug/init.lua", source), ("spec/a_spec.lua", spec)]);
    project.write("types/love/love.lua", "love = {}\n");
    project.write("nvelope.json", r#"{ "name": "myplug", "libs": ["./types/love"] }"#);
    passes(&project, &[]);
    fails(&project, &["--host", "nvim --clean -l"]);
}

#[test]
fn gives_the_driver_of_neovim_only_to_a_project_with_that_library() {
    let spec = "it('starts one', function() assert.ok(require('nvl.test.neovim').Nvim) end)";
    passes(&neovim_project(&[("spec/a_spec.lua", spec)]), &[]);
    contains(&fails(&project(&[("spec/a_spec.lua", spec)]), &[]), "module 'nvl.test.neovim' not found");
}

#[test]
fn fails_the_case_whose_callback_raised_in_neovim() {
    let project = neovim_project(&[(
        "spec/callback_spec.lua",
        "\
vim.api.nvim_create_autocmd('User', {
  pattern = 'Boom',
  callback = function() error 'callback broke' end,
})
it('fires the autocmd', function() vim.api.nvim_exec_autocmds('User', { pattern = 'Boom' }) end)
it('runs after it', function() end)
it('schedules a failing callback', function()
  vim.schedule(function() error 'scheduled broke' end)
end)
it('catches its own errors', function()
  assert.equal(pcall(vim.cmd, 'notacommand'), false)
  assert.equal(pcall(error, 'expected'), false)
end)
it('reports an error on purpose', function()
  vim.notify('expected', vim.log.levels.ERROR)
  vim.v.errmsg = ''
end)
",
    )]);
    let out = without_times(&fails(&project, &[]));
    contains(
        &out,
        "  ✗ fires the autocmd\n  ✓ runs after it\n  ✗ schedules a failing callback\n\
         \x20 ✓ catches its own errors\n  ✓ reports an error on purpose\n",
    );
    contains(&out, "Neovim reported an error the case did not raise:\n");
    contains(&out, "callback broke");
    contains(&out, "scheduled broke");
}

// ----------------------------------------------------------------------------
// --coverage
// ----------------------------------------------------------------------------

/// Two functions with one line each. Lines 3 and 6 run only when something calls them.
const TWO_FUNCTIONS: &str = "\
local M = {}
function M.near()
  return 1
end
function M.far()
  return 2
end
return M
";

#[test]
fn reports_which_lines_of_lua_ran_and_leaves_vendored_files_out() {
    let project = project(&[
        ("lua/mod/init.lua", TWO_FUNCTIONS),
        ("lua/mod/vendor/dep.lua", "return {}"),
        ("lua/unused.lua", "local M = {}\nM.a = 1\nM.b = 2\nreturn M\n"),
        ("spec/a_spec.lua", "it('calls one', function() assert.equal(require('mod').near(), 1) end)\n"),
    ]);
    let out = passes(&project, &["--coverage"]);
    contains(
        &out,
        "\nCoverage\n  lua/mod/init.lua   87.5%  7/8  missed: 6\n  lua/unused.lua      0.0%  0/4  missed: 1-4\n\
         \x20 total              58.3%  7/12\n",
    );
    contains(&passes(&project, &["--coverage", "--color"]), "\x1b[33m  87.5%\x1b[0m  7/8\x1b[2m  missed: 6\x1b[0m\n");
    lacks(&passes(&project, &[]), "Coverage");
}

#[test]
fn counts_the_lines_that_each_worker_runs() {
    let project = project(&[
        ("lua/mod.lua", TWO_FUNCTIONS),
        ("spec/a_spec.lua", "it('near', function() require('mod').near() end)\nit('b', function() end)\n"),
        ("spec/b_spec.lua", "it('b', function() end)\nit('far', function() require('mod').far() end)\n"),
    ]);
    contains(&passes(&project, &["--coverage"]), "lua/mod.lua  100.0%  8/8\n");
    contains(&passes(&project, &["--coverage", "--isolate", "case"]), "lua/mod.lua  100.0%  8/8\n");
}

#[test]
fn counts_the_lines_that_ran_before_a_worker_was_stopped() {
    let source = "local M = {}\nfunction M.hang()\n  while true do end\nend\nfunction M.exit()\n  os.exit(3)\nend\nreturn M\n";
    let project = project(&[
        ("lua/mod.lua", source),
        ("spec/a_spec.lua", "it('hangs', function() require('mod').hang() end)\n"),
        ("spec/b_spec.lua", "it('exits', function() require('mod').exit() end)\n"),
    ]);
    contains(&fails(&project, &["--coverage", "--timeout", "1000"]), "lua/mod.lua  100.0%  8/8\n");
}

#[test]
fn leaves_out_the_lines_that_luacov_markers_disable() {
    let source = "\
-- Prose that mentions -- luacov: disable is not a marker.
local M = {}
-- luacov: disable
function M.disabled()
  return 1
end
-- luacov: enable
function M.counted()
  return 2
end
-- luacov: disable
function M.disabled_to_the_end()
  return 3
end
return M
";
    let project = project(&[("lua/marked.lua", source), ("spec/a_spec.lua", "it('a', function() require 'marked' end)\n")]);
    contains(&passes(&project, &["--coverage"]), "lua/marked.lua   75.0%  3/4  missed: 9\n");
}

#[test]
fn does_not_miss_the_end_of_a_function_that_ends_in_an_error() {
    let project = project(&[
        ("lua/fail.lua", "local M = {}\nfunction M.fail()\n  error 'always'\nend\nreturn M\n"),
        ("spec/a_spec.lua", "it('a', function() assert.raises(require('fail').fail, 'always') end)\n"),
    ]);
    contains(&passes(&project, &["--coverage"]), "lua/fail.lua  100.0%  5/5\n");
}

#[test]
fn leaves_type_stubs_out_of_the_coverage() {
    let project = project(&[
        ("lua/mod.lua", "return {}\n"),
        ("lua/mod.types.lua", "---@meta\n---@class mod.Thing\n---@field name string\n"),
        ("spec/a_spec.lua", "it('a', function() require 'mod' end)\n"),
    ]);
    contains(&passes(&project, &["--coverage"]), "Coverage\n  lua/mod.lua  100.0%  1/1\n  total        100.0%  1/1\n");
}

#[test]
fn reports_a_file_that_does_not_load_in_the_coverage() {
    let project = project(&[("lua/broken.lua", "this is not lua ("), ("spec/a_spec.lua", "it('a', function() end)\n")]);
    contains(&passes(&project, &["--coverage"]), "lua/broken.lua       -  0/0  did not load: ");
}

#[test]
fn refuses_coverage_of_the_lowered_copy_and_of_a_host_that_cannot_list_its_lines() {
    let project = project(&[("lua/mod.lua", "return {}\n"), ("spec/a_spec.lua", "it('a', function() end)\n")]);
    let output = project.nvl(&["test", "--coverage", "--lower"]);
    assert_eq!(output.code, Some(1), "{output:#?}");
    contains(&output.stderr, "cannot be used with");
    if Command::new("lua5.1").arg("-v").output().is_ok() {
        project.nvl(&["test", "--coverage", "--host", "lua5.1"]).fails("--coverage needs a host with LuaJIT");
    }
}

#[test]
fn counts_the_lines_that_a_second_neovim_and_a_script_run() {
    let tool = "\
local function unused()
  return 1
end
if arg[1] == 'fail' then
  io.stderr:write 'failing\\n'
  os.exit(1)
end
io.stdout:write 'ok\\n'
";
    let project = neovim_project(&[
        ("lua/mod.lua", TWO_FUNCTIONS),
        ("lua/tool.lua", tool),
        (
            "spec/a_spec.lua",
            "\
local Nvim = require('nvl.test.neovim').Nvim
it('uses the module here and in a second Neovim', function()
  assert.equal(require('mod').near(), 1)
  local nv = Nvim.start()
  assert.equal(nv:run(function() return require('mod').far() end), 2)
  nv:stop()
end)
it('runs the script to its end and to a failure', function()
  assert.equal(Nvim.script('lua/tool.lua').code, 0)
  assert.equal(Nvim.script('tool.lua', { 'fail' }, { cwd = 'lua' }).code, 1)
end)
",
        ),
    ]);
    let out = passes(&project, &["--coverage"]);
    contains(&out, "lua/mod.lua   100.0%  8/8\n");
    contains(&out, "lua/tool.lua   83.3%  5/6  missed: 2\n");
}

// ----------------------------------------------------------------------------
// The specs of this project
// ----------------------------------------------------------------------------

#[test]
fn passes_the_specs_of_nvl_test_itself_in_neovim_and_in_plain_luajit() {
    let root = env!("CARGO_MANIFEST_DIR");
    let output = nvl(&["-C", root, "test"]);
    assert_eq!(output.code, Some(0), "{}{}", output.stdout, output.stderr);

    let plain = Project::new(&[]);
    for name in ["assert_spec.lua", "inspect_spec.lua"] {
        plain.write(&format!("spec/{name}"), &read(&format!("{root}/spec/{name}")));
    }
    passes(&plain, &[]);
}

// ----------------------------------------------------------------------------
// --lower
// ----------------------------------------------------------------------------

/// `const` and `??`, which only the newest LuaJIT loads.
const NEW_SYNTAX: &str = "const M = {}\nfunction M.pick(v) return v ?? 'none' end\nreturn M\n";

#[test]
fn runs_the_specs_on_a_copy_of_the_project_in_lua_5_1() {
    let project = project(&[
        ("lua/my/init.lua", NEW_SYNTAX),
        ("lua/my/data.txt", "data"),
        ("spec/.data/hidden.txt", "hidden"),
        ("spec/broken.lua", "local = 1\n"),
        ("spec/a_spec.lua", "it('a', function()
  const text = assert(io.open('lua/my/init.lua')):read '*a'
  assert.equal(text:match 'const', nil)
  assert.equal(assert(io.open 'lua/my/data.txt'):read '*a', 'data')
  assert.matches(assert(io.open 'spec/.data/hidden.txt'):read '*a', 'hidden')
  assert.equal(require('my').pick(), 'none')
  assert(io.open('left-behind', 'w')):close()
end)
it('b', function() require('my').pick(nil + 1) end)
"),
    ]);
    let out = fails(&project, &["--lower"]);
    contains(&out, "✓ a");
    contains(&out, "spec/a_spec.lua:15:");
    assert!(!project.has("left-behind"));
    assert_eq!(project.read("lua/my/init.lua"), NEW_SYNTAX);
}

#[test]
fn refuses_to_lower_a_module_that_lua_5_1_cannot_express() {
    let project = project(&[("lua/my/init.lua", "::a:: goto a\n"), ("spec/a_spec.lua", "it('a', function() end)\n")]);
    project.nvl(&["test", "--lower"]).fails("lua/my/init.lua: cannot compile: 1:1: Lua 5.1 has no labels");
}

#[test]
#[cfg(unix)]
fn says_how_to_run_syntax_that_the_host_cannot_load() {
    if Command::new("lua5.1").arg("-v").output().is_err() {
        return;
    }
    let project = project(&[("lua/my/init.lua", NEW_SYNTAX), ("spec/a_spec.lua", "it('a', function() require 'my' end)\n")]);
    contains(&fails(&project, &["--host", "lua5.1"]), "lua/my/init.lua has syntax that this host cannot load");
    passes(&project, &["--host", "lua5.1", "--lower"]);
}

// ----------------------------------------------------------------------------
// Build scripts
// ----------------------------------------------------------------------------

#[test]
fn runs_the_build_scripts_before_the_specs() {
    let project = project(&[
        ("lua/limits.build.lua", "return { max = 1 }\n"),
        ("spec/a_spec.lua", "it('reads the limit', function() assert.equal(require('limits').max, 2) end)\n"),
    ]);
    contains(&fails(&project, &[]), "built lua/limits.lua");
    project.write("lua/limits.build.lua", "return { max = 2 }\n");
    passes(&project, &[]);
    lacks(&passes(&project, &[]), "built");
}
