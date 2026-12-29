// SPDX-License-Identifier: MPL-2.0
//! The real app, started as a user starts it: it ends without a crash and in
//! the memory it may use. CI runs this for a debug build, which also stops at
//! a failed `debug_assert!` and at a number that overflows, and for a release
//! build, and puts the numbers in the summary of the run.
//!
//! The two gates need a display, and nothing else that measures at the same
//! time: `cargo test --test crash_and_memory -- --ignored --test-threads=1`.
use rosoom_core::edit::DiagramSession;
use rosoom_slint::{EditorWindow, editor, finish_painting};
use slint::{ComponentHandle, PhysicalSize};
use std::{
    fmt::Write,
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

#[path = "support/memory.rs"]
mod memory;
use memory::{MIB, own_peak, run};

const APP: &str = env!("CARGO_BIN_EXE_rosoom");
const DEBUG: bool = cfg!(debug_assertions);
/// Every format that holds a whole diagram.
const FORMATS: [&str; 7] = ["drawio", "odg", "fodg", "otg", "svg", "mmd", "dot"];
const SHAPES: usize = 2_000;
/// A program that takes longer hangs, or waits for an answer.
const PATIENCE: Duration = Duration::from_secs(300);

/// What this program does when a test starts it again.
const CASE: &str = "ROSOOM_MEMORY_CASE";
const FOLDER: &str = "ROSOOM_MEMORY_FOLDER";
const FILE: &str = "ROSOOM_MEMORY_FILE";

/// The most memory a run may use, in MiB: about half more than what it needs
/// on the system that needs most.
#[derive(Clone, Copy)]
enum Limit {
    Terminal,
    TerminalLarge,
    Window,
    WindowLarge,
}

impl Limit {
    fn mib(self) -> u64 {
        let (release, debug) = match self {
            Self::Terminal => (50, 110),
            Self::TerminalLarge => (110, 170),
            Self::Window => (150, 250),
            Self::WindowLarge => (170, 250),
        };
        if DEBUG { debug } else { release }
    }
}

/// The rows of the summary, and what went wrong. Every run is measured before
/// the test fails, so that the table is whole.
struct Gate {
    folder: PathBuf,
    wrong: Vec<String>,
}

impl Gate {
    fn new(folder: &Path) -> Self {
        // The name of the test is on the line before.
        println!();
        println!("memory | mode | scenario | peak_rss_mib | limit_mib |");
        println!("memory | --- | --- | ---: | ---: |");
        Self {
            folder: folder.to_owned(),
            wrong: vec![],
        }
    }

    /// Nothing of the user is read or changed.
    fn command(&self, program: impl AsRef<std::ffi::OsStr>) -> Command {
        let state = self.folder.join("state");
        fs::create_dir_all(&state).unwrap();
        let mut command = Command::new(program);
        for name in [
            "LOCALAPPDATA",
            "APPDATA",
            "HOME",
            "XDG_STATE_HOME",
            "XDG_DATA_HOME",
            "XDG_CONFIG_HOME",
            "XDG_CACHE_HOME",
        ] {
            command.env(name, &state);
        }
        command.env("MAKTAB_SETTINGS_DIR", state.join("settings"));
        command.env("RUST_BACKTRACE", "1");
        command
    }

    fn check(&mut self, scenario: &str, limit: Limit, command: &mut Command) {
        self.check_with(scenario, limit, command, |_| {});
    }

    /// `asks` can tell the program to end. It gets the number of the process.
    fn check_with(
        &mut self,
        scenario: &str,
        limit: Limit,
        command: &mut Command,
        asks: impl FnMut(u32),
    ) {
        let ended = run(command, &self.folder, PATIENCE, asks);
        let (peak, limit) = (ended.peak, limit.mib());
        let mode = if DEBUG { "debug" } else { "release" };
        println!(
            "memory | {mode} | {scenario} | {:.1} | {limit} |",
            peak as f64 / MIB as f64
        );
        let mut wrong = vec![];
        if !ended.status.success() {
            wrong.push(format!("it ended with {}", ended.status));
        }
        for word in ["panicked", "overflow", "abort", "fatal", "Unable to"] {
            if ended.said.contains(word) {
                wrong.push(format!("it said “{word}”"));
            }
        }
        if !(MIB..=limit * MIB).contains(&peak) {
            wrong.push(format!("it used {peak} bytes, not 1 to {limit} MiB"));
        }
        if !wrong.is_empty() {
            let wrong = wrong.join(", ");
            self.wrong
                .push(format!("{scenario}: {wrong}\n{}", ended.said));
        }
    }

    fn end(mut self) {
        // What the app itself wrote down in all of these runs.
        let mut left = vec![self.folder.join("state")];
        while let Some(path) = left.pop() {
            if path.is_dir() {
                left.extend(fs::read_dir(path).unwrap().map(|e| e.unwrap().path()));
            } else if path.extension().is_some_and(|e| e == "log") {
                let log = fs::read_to_string(path).unwrap();
                let errors: Vec<_> = log.lines().filter(|l| l.contains(" ERROR ")).collect();
                if !errors.is_empty() {
                    self.wrong.push(format!("in the log: {errors:#?}"));
                }
            }
        }
        assert!(self.wrong.is_empty(), "\n{}", self.wrong.join("\n\n"));
    }
}

/// A drawing as large as people make them, with lines between its shapes. It
/// is written as text, as this program has to stay smaller than the app: Linux
/// counts the memory of the program that starts another one as used by both.
fn large() -> String {
    let mut xml = String::from(
        r#"<mxfile><diagram id="p" name="كبير"><mxGraphModel pageWidth="5000" pageHeight="4000"><root><mxCell id="0"/><mxCell id="1" parent="0"/>"#,
    );
    for i in 0..SHAPES {
        let (x, y) = (i % 50 * 98 + 10, i / 50 * 98 + 10);
        let label = if i % 2 == 0 { "طلب" } else { "Order" };
        let shape = ["rounded=0;", "ellipse;", "rhombus;"][i % 3];
        write!(
            xml,
            r##"<mxCell id="s{i}" value="{label} {i}" style="{shape}html=1;fillColor=#DAE8FC;" vertex="1" parent="1"><mxGeometry x="{x}" y="{y}" width="70" height="50" as="geometry"/></mxCell>"##
        )
        .unwrap();
    }
    for i in (0..SHAPES).filter(|i| i % 50 != 49) {
        write!(
            xml,
            r#"<mxCell id="e{i}" style="edgeStyle=orthogonalEdgeStyle;" edge="1" parent="1" source="s{i}" target="s{}"><mxGeometry relative="1" as="geometry"/></mxCell>"#,
            i + 1
        )
        .unwrap();
    }
    xml.push_str("</root></mxGraphModel></diagram></mxfile>");
    xml
}

fn small() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/example.drawio")
}

/// The app reads the file, as a large page is compressed in it. Another program
/// does that, as this one has to stay small.
fn shapes(gate: &Gate, file: &Path) -> usize {
    let count = gate.folder.join("shapes");
    let _ = fs::remove_file(&count);
    let read = again(gate, "count").env(FILE, file).output().unwrap();
    assert!(read.status.success(), "{read:?}");
    fs::read_to_string(count).unwrap().parse().unwrap()
}

/// Saves the drawing in every format, and opens each of these files again to
/// save it as `.drawio`. Gives the files.
fn convert_all(gate: &mut Gate, name: &str, source: &Path, limit: Limit) -> Vec<PathBuf> {
    let mut files = vec![];
    for format in FORMATS {
        let file = gate.folder.join(format!("{name}.{format}"));
        let mut command = gate.command(APP);
        command.arg(source).arg(&file);
        gate.check(&format!("{name}: saved as {format}"), limit, &mut command);

        let back = gate.folder.join(format!("{name}-from-{format}.drawio"));
        let mut command = gate.command(APP);
        command.arg(&file).arg(&back);
        gate.check(
            &format!("{name}: {format} opened again"),
            limit,
            &mut command,
        );
        let found = shapes(gate, &back);
        if found == 0 || (name == "large" && found != SHAPES) {
            let wrong = format!("{name}: {found} shapes came back from {format}");
            gate.wrong.push(wrong);
        }
        files.push(file);
    }
    files
}

/// Opens the file in the window of the app, which draws it and closes.
fn show(gate: &mut Gate, file: &Path, limit: Limit) {
    let name = file.file_name().unwrap().to_str().unwrap();
    let picture = gate.folder.join(format!("{name}.png"));
    let mut command = gate.command(APP);
    command.arg(file).arg(&picture);
    gate.check(&format!("{name} in the window"), limit, &mut command);
    let drawn = fs::read(&picture).is_ok_and(|bytes| bytes.starts_with(b"\x89PNG"));
    if !drawn {
        gate.wrong
            .push(format!("{name}: the window has no picture"));
    }
}

/// The window for editing is closed as with its button. On the other systems
/// only a signal reaches it from outside, which is no clean end.
#[cfg(windows)]
fn edit(gate: &mut Gate, file: &Path, limit: Limit) {
    let name = file.file_name().unwrap().to_str().unwrap().to_owned();
    let mut command = gate.command(APP);
    command.arg(file);
    let mut last = std::time::Instant::now() + Duration::from_secs(5);
    gate.check_with(
        &format!("{name} edited and closed"),
        limit,
        &mut command,
        |id| {
            // Until the window is there nobody hears it.
            if last.elapsed() > Duration::from_secs(2) {
                last = std::time::Instant::now();
                let _ = Command::new("taskkill")
                    .args(["/PID", &id.to_string()])
                    .output();
            }
        },
    );
}

#[test]
#[ignore = "needs a display and a quiet computer, see above"]
fn the_app_ends_well_and_stays_in_its_memory() {
    let dir = tempfile::tempdir().unwrap();
    let mut gate = Gate::new(dir.path());
    let source = dir.path().join("large-source.drawio");
    fs::write(&source, large()).unwrap();

    for file in convert_all(&mut gate, "small", &small(), Limit::Terminal) {
        show(&mut gate, &file, Limit::Window);
    }
    let files = convert_all(&mut gate, "large", &source, Limit::TerminalLarge);
    // A drawing that Rosoom wrote, and one that it has to lay out.
    for file in files.iter().filter(|f| {
        ["drawio", "odg", "svg", "mmd"]
            .iter()
            .any(|e| f.ends_with(format!("large.{e}")))
    }) {
        show(&mut gate, file, Limit::WindowLarge);
    }
    #[cfg(windows)]
    for (file, limit) in [(small(), Limit::Window), (source, Limit::WindowLarge)] {
        edit(&mut gate, &file, limit);
    }
    gate.end();
}

/// One window with a file: opened, drawn, changed, exported and closed.
fn round(file: &Path, copy: &Path) {
    let ui: EditorWindow = editor(Some(file)).unwrap();
    ui.window().set_size(PhysicalSize::new(1360, 840));
    ui.show().unwrap();
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(50));
    finish_painting(&ui);
    ui.invoke_insert(0);
    finish_painting(&ui);
    let _ = fs::remove_file(copy);
    ui.invoke_write_file(copy.to_str().unwrap().into(), true);
    assert_eq!(ui.get_error(), "");
    assert!(copy.metadata().unwrap().len() > 0);
    ui.hide().unwrap();
    drop(ui);
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(50));
}

/// The memory after the first rounds, and after many more.
fn rounds(folder: &Path, files: &[PathBuf], first: usize, more: usize) {
    i_slint_backend_testing::init_no_event_loop();
    let mut peaks = vec![];
    for i in 0..first + more {
        if i == first {
            peaks.push(own_peak());
        }
        let file = &files[i % files.len()];
        let ending = file.extension().unwrap().to_str().unwrap();
        round(file, &folder.join(format!("copy.{ending}")));
    }
    peaks.push(own_peak());
    fs::write(folder.join("peaks"), format!("{} {}", peaks[0], peaks[1])).unwrap();
}

/// Not a test of its own: the tests start this program again to measure it.
#[test]
fn a_program_for_the_other_tests() {
    let Ok(case) = std::env::var(CASE) else {
        return;
    };
    let folder = PathBuf::from(std::env::var_os(FOLDER).unwrap());
    match case.as_str() {
        "hold" => {
            let held = std::hint::black_box(vec![1u8; 64 * MIB as usize]);
            fs::write(folder.join("own"), own_peak().to_string()).unwrap();
            drop(held);
        }
        "panic" => panic!("on purpose"),
        "count" => {
            let bytes = fs::read(std::env::var_os(FILE).unwrap()).unwrap_or_default();
            let found: usize = DiagramSession::from_drawio(&bytes).map_or(0, |session| {
                session.pages().iter().map(|p| p.nodes.len()).sum()
            });
            fs::write(folder.join("shapes"), found.to_string()).unwrap();
        }
        "small" => {
            let files: Vec<_> = FORMATS
                .iter()
                .map(|format| folder.join(format!("small.{format}")))
                .collect();
            rounds(&folder, &files, 14, 28);
        }
        "large" => rounds(&folder, &[folder.join("large.drawio")], 3, 6),
        other => panic!("no case {other}"),
    }
}

fn again(gate: &Gate, case: &str) -> Command {
    let mut command = gate.command(std::env::current_exe().unwrap());
    command
        .args(["--exact", "a_program_for_the_other_tests", "--nocapture"])
        .env(CASE, case)
        .env(FOLDER, &gate.folder);
    command
}

#[test]
#[ignore = "needs a quiet computer, see above"]
fn windows_that_are_closed_leave_no_memory_behind() {
    let dir = tempfile::tempdir().unwrap();
    let mut gate = Gate::new(dir.path());
    for format in FORMATS {
        let file = dir.path().join(format!("small.{format}"));
        let made = gate.command(APP).arg(small()).arg(&file).output().unwrap();
        assert!(made.status.success(), "{format}: {made:?}");
    }
    fs::write(dir.path().join("large.drawio"), large()).unwrap();
    for (case, limit, growth) in [
        ("small", Limit::Window, 8),
        ("large", Limit::WindowLarge, 16),
    ] {
        let mut command = again(&gate, case);
        // macOS keeps large blocks that were given back, up to about 150 MiB,
        // and counts them as used. Without that, what grows is a leak.
        command.env("MallocLargeCache", "0");
        gate.check(&format!("{case}: many windows"), limit, &mut command);
        let peaks = fs::read_to_string(dir.path().join("peaks")).unwrap_or_default();
        let _ = fs::remove_file(dir.path().join("peaks"));
        let peaks: Vec<u64> = peaks.split(' ').filter_map(|n| n.parse().ok()).collect();
        let [first, last] = peaks[..] else {
            gate.wrong.push(format!("{case}: no numbers"));
            continue;
        };
        let grown = last - first;
        let mode = if DEBUG { "debug" } else { "release" };
        println!(
            "memory | {mode} | {case}: growth after the first windows | {:.1} | {growth} |",
            grown as f64 / MIB as f64
        );
        if grown > growth * MIB {
            let wrong = format!("{case}: {grown} bytes more, from {first} to {last}");
            gate.wrong.push(wrong);
        }
    }
    gate.end();
}

/// 64 MiB are 64 MiB on every system, for this program and for one it starts.
#[test]
fn memory_is_measured_in_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let gate = Gate::new(dir.path());
    let ended = run(&mut again(&gate, "hold"), dir.path(), PATIENCE, |_| {});
    assert!(ended.status.success(), "{}", ended.said);
    let own: u64 = fs::read_to_string(dir.path().join("own"))
        .unwrap()
        .parse()
        .unwrap();
    for peak in [own, ended.peak] {
        assert!((64 * MIB..200 * MIB).contains(&peak), "{peak}");
    }
}

#[test]
fn a_crash_is_noticed() {
    let dir = tempfile::tempdir().unwrap();
    let mut gate = Gate::new(dir.path());
    let mut command = again(&gate, "panic");
    gate.check("a crash on purpose", Limit::Window, &mut command);
    assert_eq!(gate.wrong.len(), 1);
    assert!(gate.wrong[0].contains("it ended with"));
    assert!(gate.wrong[0].contains("it said “panicked”"));
}
