// SPDX-License-Identifier: AGPL-3.0-only
//! `vulcan serve`, run as the built program and driven by an MCP client.

mod common;

use std::io::{BufRead, BufReader, Lines};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

use rmcp::ServiceExt;
use rmcp::model::CallToolRequestParams;
use rmcp::service::{RoleClient, RunningService};
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use serde_json::{Value, json};

use crate::common::{Folder, assert_corners, write_stl};

/// The size of the mesh that replaces the first one.
const REPLACEMENT: [f64; 3] = [4.0, 6.0, 8.0];

/// How many working folders the runs of the program have left in `folder`.
fn runs(folder: &Folder) -> usize {
    let found = find(&folder.0, "recovery").expect("the program made its data folder");
    let entries = std::fs::read_dir(found).unwrap();
    entries
        .filter(|entry| entry.as_ref().unwrap().path().is_dir())
        .count()
}

/// Waits until the recovery copy holds `text` and is marked as one to recover.
async fn wait_for_copy(folder: &Folder, text: &str) {
    let slot = find(&folder.0, "slot-0").expect("the program made its working folder");
    let holds = |file: &str, text: &str| {
        std::fs::read_to_string(slot.join(file)).is_ok_and(|found| found.contains(text))
    };
    for _ in 0..600 {
        // The manifest names the folder of the whole copy, one of two that take turns.
        let copied = ["a", "b"].into_iter().any(|copy| {
            holds("run.json", &format!("\"copy\":\"{copy}\""))
                && holds(&format!("{copy}/graph.json"), text)
                && holds(&format!("{copy}/history.json"), text)
        });
        if copied && holds("run.json", "\"changed\":true") {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("no recovery copy within a minute");
}

/// The first folder named `name` under `root`.
fn find(root: &Path, name: &str) -> Option<PathBuf> {
    for entry in std::fs::read_dir(root).ok()? {
        let path = entry.ok()?.path();
        if !path.is_dir() {
            continue;
        }
        if path.file_name().is_some_and(|found| found == name) {
            return Some(path);
        }
        if let Some(found) = find(&path, name) {
            return Some(found);
        }
    }
    None
}

/// A running `vulcan serve`.
struct Program(Child);

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A running `vulcan serve` with a client connected to it.
struct Served {
    program: Program,
    /// What the program prints after the address and the key file.
    output: Lines<BufReader<ChildStdout>>,
    client: RunningService<RoleClient, ()>,
}

impl Served {
    async fn start(folder: &Folder, project: Option<&Path>) -> Served {
        let mut command = Command::new(env!("CARGO_BIN_EXE_vulcan"));
        command.arg("serve").args(project).stdout(Stdio::piped());
        for name in [
            "APPDATA",
            "LOCALAPPDATA",
            "HOME",
            "XDG_CONFIG_HOME",
            "XDG_DATA_HOME",
        ] {
            command.env(name, &folder.0);
        }
        // A program built to record timings writes them to this file and not into the crate.
        command.env("VULCAN_PROFILE_OUT", folder.0.join("profile.txt"));
        // A console of its own without a window, so that Ctrl+C reaches it alone.
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
        // A program passes on to its children that it ignores Ctrl+C, and what runs the tests may
        // do so.
        #[cfg(windows)]
        // SAFETY: the call takes no pointer and changes only how this process treats Ctrl+C.
        unsafe {
            windows_sys::Win32::System::Console::SetConsoleCtrlHandler(None, 0);
        }
        let mut program = Program(command.spawn().unwrap());
        let mut lines = BufReader::new(program.0.stdout.take().unwrap()).lines();
        let mut line = |start: &str| {
            let line = lines.next().expect("the program prints a line").unwrap();
            line.strip_prefix(start).expect(&line).to_owned()
        };
        let url = line("Listening on ");
        let key_file = line("The access key is in ");
        let key = std::fs::read_to_string(key_file).unwrap();
        assert_eq!(key.len(), 64, "32 bytes in hexadecimal");
        let config = StreamableHttpClientTransportConfig::with_uri(url).auth_header(key);
        let transport = StreamableHttpClientTransport::from_config(config);
        let client = ().serve(transport).await.unwrap();
        Served {
            program,
            output: lines,
            client,
        }
    }

    /// Calls the tool `name` and returns its answer.
    async fn call(&self, name: &'static str, arguments: Value) -> Value {
        let arguments = arguments.as_object().unwrap().clone();
        let request = CallToolRequestParams::new(name).with_arguments(arguments);
        let result = self.client.call_tool(request).await.unwrap();
        assert_ne!(result.is_error, Some(true), "{name}: {:?}", result.content);
        result.structured_content.unwrap()
    }

    /// Runs a command and waits until its job, if it starts one, and every step are done.
    async fn run(&self, command: &str, params: Value) {
        let arguments = json!({ "command": command, "params": params });
        let ran = self.call("run_command", arguments).await;
        if let Some(job) = ran["job"].as_u64() {
            self.call("wait", json!({ "until": { "job_done": job } }))
                .await;
            let jobs = self.call("list_jobs", json!({})).await;
            let mut rows = jobs["jobs"].as_array().unwrap().iter();
            let row = rows.find(|row| row["job"] == job).unwrap();
            assert_eq!(row["state"], "done", "{command}: {row}");
        }
        let waited = self.call("wait", json!({ "until": "steps_ready" })).await;
        assert_eq!(waited["reached"], true);
    }

    /// Recovers the first run the program offers.
    async fn recover(&self) {
        let offered = self.project().await;
        let run = offered["crashed"][0]["id"]
            .as_str()
            .expect("a run to recover");
        self.run("file.recover", json!({ "run": { "text": run } }))
            .await;
    }

    async fn project(&self) -> Value {
        self.call("read_project", json!({})).await
    }

    async fn history(&self) -> Value {
        self.call("read_history", json!({})).await
    }

    /// Sends Ctrl+C, waits until the program has ended in order and returns what it printed then.
    fn stop(mut self) -> Vec<String> {
        interrupt(self.program.0.id());
        // The operating system can take most of a minute to free the graphics device.
        let until = Instant::now() + Duration::from_secs(120);
        loop {
            if let Some(status) = self.program.0.try_wait().unwrap() {
                assert!(status.success(), "{status}");
                return self.output.map(Result::unwrap).collect();
            }
            assert!(Instant::now() < until, "the program did not end on Ctrl+C");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// Sends Ctrl+C to the console of the process `id`, from a helper that joins that console.
#[cfg(windows)]
fn interrupt(id: u32) {
    let import = |signature: &str| {
        format!("[DllImport(\"kernel32.dll\")] public static extern bool {signature};")
    };
    let members = [
        import("FreeConsole()"),
        import("AttachConsole(uint id)"),
        import("SetConsoleCtrlHandler(System.IntPtr handler, bool add)"),
        import("GenerateConsoleCtrlEvent(uint signal, uint group)"),
    ]
    .concat();
    let script = [
        format!("$k = Add-Type -PassThru -Name K -Namespace V -MemberDefinition '{members}'"),
        "[void]$k::FreeConsole()".to_owned(),
        format!("if (-not $k::AttachConsole({id})) {{ exit 1 }}"),
        "[void]$k::SetConsoleCtrlHandler([System.IntPtr]::Zero, $true)".to_owned(),
        "if (-not $k::GenerateConsoleCtrlEvent(0, 0)) { exit 2 }".to_owned(),
    ]
    .join("; ");
    let status = Command::new("powershell")
        .args(["-NoProfile", "-Command", &script])
        .status()
        .unwrap();
    assert!(status.success(), "{status}");
}

#[cfg(unix)]
fn interrupt(id: u32) {
    let status = Command::new("kill")
        .args(["-INT", &id.to_string()])
        .status()
        .unwrap();
    assert!(status.success(), "{status}");
}

/// Checks that `project` holds the objects of `common::records` and shows the added step.
fn assert_records(project: &Value) {
    let objects = project["objects"].as_array().unwrap();
    let records = common::records();
    let records = records.as_array().unwrap();
    assert_eq!(objects.len(), records.len(), "{objects:?}");
    for (object, record) in objects.iter().zip(records) {
        assert_eq!(object["id"], record["id"]);
        assert_eq!(object["kind"], record["kind"]);
        for (name, value) in record["values"].as_object().unwrap() {
            assert_eq!(&object["values"][name], value, "{name} of {object}");
        }
    }
    assert_eq!(project["shown"], json!([{ "model": 5, "step": 10 }]));
}

#[tokio::test]
async fn the_whole_session_runs_over_mcp() {
    let folder = Folder::new("serve-session");
    let (first, second) = (folder.file("first.stl"), folder.file("second.stl"));
    let replacement = folder.file("replacement.stl");
    write_stl(&first, common::FIRST);
    write_stl(&second, common::SECOND);
    write_stl(&replacement, REPLACEMENT);
    let (saved, export) = (folder.file("kit.vulcan"), folder.file("kit.stl"));
    let export_group = json!({ "path": { "path": export }, "models": { "refs": [9] } });

    let served = Served::start(&folder, None).await;
    for (command, params) in common::session(&first, &second) {
        served.run(command, params).await;
    }
    assert_records(&served.project().await);
    let history = served.history().await;
    let rows = history["rows"].as_array().unwrap();
    assert!(
        rows.iter().any(|row| row["side_branch"]["count"] == 1),
        "{rows:?}"
    );

    let path = json!({ "path": { "path": saved } });
    served.run("file.save_as", path.clone()).await;
    served.run("file.new", json!({})).await;
    served.run("file.open", path).await;
    let reopened = served.project().await;
    assert_records(&reopened);
    assert_eq!(reopened["project"]["modified"], false);
    assert_eq!(served.history().await, history);

    served.run("file.export", export_group.clone()).await;
    assert_corners(&export, common::exported(common::FIRST));

    served
        .run("select.set", json!({ "step": { "ref": 3 } }))
        .await;
    let replace = json!({ "path": { "path": replacement } });
    served.run("step.replace_file", replace).await;
    served.run("file.export", export_group).await;
    assert_corners(&export, common::exported(REPLACEMENT));

    // A wire past a step says so, and the save that follows says nothing of its own.
    let wire = json!({ "command": "graph.connect", "params": {
        "from": { "ref": 3 }, "to": { "ref": 4 }, "input": { "text": "input" } } });
    assert_ne!(served.call("run_command", wire).await["status"], "");
    let copy = json!({ "path": { "path": folder.file("cut.vulcan") } });
    let save = json!({ "command": "file.save_as", "params": copy });
    assert_eq!(served.call("run_command", save).await["status"], "");

    // Slice on a machine with few pixels, so it takes little time, and save the print file.
    let machine = folder.file("small.json");
    let small = json!({
        "vulcan": "machine",
        "version": 1,
        "name": "Small",
        "values": { "size": [60, 40, 40], "pixels_x": 600, "pixels_y": 400 },
    });
    std::fs::write(&machine, small.to_string()).unwrap();
    let values = json!({
        "layer_height": 0.1, "exposure": 2.5, "bottom_exposure": 30,
        "bottom_lift_1": 6, "bottom_lift_1_speed": 1, "bottom_return_1_speed": 1,
        "normal_lift_1": 6, "normal_lift_1_speed": 1, "normal_return_1_speed": 1,
    });
    let text = |text: &str| json!({ "text": text });
    let resin = json!({ "choice": "resin" });
    let print = folder.file("kit.pp1m");
    let steps = [
        ("profile.import", json!({ "path": { "path": machine } })),
        (
            "plate.set_machine",
            json!({ "plate": { "ref": 2 }, "name": text("Small") }),
        ),
        (
            "profile.new",
            json!({ "kind": resin, "name": text("Grey") }),
        ),
        (
            "profile.set",
            json!({ "kind": resin, "name": text("Grey"), "values": text(&values.to_string()) }),
        ),
        (
            "plate.set_resin",
            json!({ "plate": { "ref": 2 }, "name": text("Grey") }),
        ),
        ("plate.arrange", json!({})),
        ("slice.run", json!({})),
    ];
    for (command, params) in steps {
        served.run(command, params).await;
    }
    let slice = served.call("read_slice", json!({})).await;
    assert!(slice["layers"].as_u64().unwrap() > 0, "{slice}");
    assert!(
        slice["numbers"]["resin_ml"].as_f64().unwrap() > 0.0,
        "{slice}"
    );
    served
        .run("slice.save", json!({ "path": { "path": print } }))
        .await;
    assert!(print.is_file());

    // Supports by rules, one more by hand between them, and what there is to read about both.
    let model = json!({ "refs": [5] });
    served.run("support.add", json!({ "models": model })).await;
    let tips = json!({ "model": 5, "with_tips": true });
    let ruled = served.call("read_supports", tips).await;
    assert!(ruled["supports"].as_u64().unwrap() > 0, "{ruled}");
    let [x, y] = [0, 1].map(|axis| {
        let tips = ruled["tips"].as_array().unwrap().iter();
        let sum: f64 = tips.map(|tip| tip["at_mm"][axis].as_f64().unwrap()).sum();
        sum / ruled["supports"].as_f64().unwrap()
    });
    let ray = json!({ "model": 5, "from": [x, y, -1.0], "direction": [0.0, 0.0, 1.0] });
    let spot = served.call("find_spot", ray).await["spot"].clone();
    let place = json!({ "model": { "ref": 5 }, "spot": spot });
    served.run("support.place", place).await;
    let after = served.call("read_supports", json!({ "model": 5 })).await;
    assert_eq!(
        after["supports"].as_u64(),
        ruled["supports"].as_u64().map(|n| n + 1)
    );
    assert_eq!(after["edits"][0]["state"], "held", "{after}");
    let deadline = Instant::now() + Duration::from_secs(30);
    let checks = loop {
        let checks = served.call("read_checks", json!({ "model": 5 })).await;
        if checks["state"] == "ready" {
            break checks;
        }
        assert!(Instant::now() < deadline, "{checks}");
    };
    assert_eq!(checks["islands"], json!([]), "{checks}");

    // With nothing unsaved, closing keeps nothing and says nothing.
    served
        .run("file.new", json!({ "discard": { "bool": true } }))
        .await;
    assert_eq!(served.stop(), Vec::<String>::new());
    assert_eq!(runs(&folder), 0, "closing removes the working folder");

    let served = Served::start(&folder, Some(&saved)).await;
    assert_records(&served.project().await);
    served.stop();
}

#[tokio::test]
async fn a_killed_program_is_recovered_at_the_next_start() {
    let folder = Folder::new("serve-recovery");
    let first = folder.file("first.stl");
    write_stl(&first, common::FIRST);

    let served = Served::start(&folder, None).await;
    let paths = json!({ "list": [{ "path": first }] });
    served.run("file.import", json!({ "paths": paths })).await;
    let rename = json!({ "object": { "ref": 5 }, "name": { "text": "Kept" } });
    served.run("object.rename", rename).await;
    let before = served.project().await;
    let history = served.history().await;
    wait_for_copy(&folder, "Kept").await;
    drop(served);

    let served = Served::start(&folder, None).await;
    served.recover().await;
    let after = served.project().await;
    assert_eq!(after["objects"], before["objects"]);
    assert_eq!(served.history().await, history);
    assert_eq!(
        served.stop(),
        ["Unsaved changes are kept: the next start offers them for recovery."]
    );

    // A write of the key that stopped before its first byte.
    let data = find(&folder.0, "recovery").unwrap();
    std::fs::write(data.with_file_name("serve.key"), "").unwrap();
    let served = Served::start(&folder, None).await;
    served.recover().await;
    assert_eq!(served.project().await["objects"], before["objects"]);
    let saved = json!({ "path": { "path": folder.file("kept.vulcan") } });
    served.run("file.save_as", saved).await;
    served.stop();
    assert_eq!(
        runs(&folder),
        0,
        "the recovered copy and this run's folder are gone"
    );
}
