// SPDX-License-Identifier: AGPL-3.0-only
//! `vulcan serve`, run as the built program and driven by an MCP client.

mod common;

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use rmcp::ServiceExt;
use rmcp::model::CallToolRequestParams;
use rmcp::service::{RoleClient, RunningService};
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use serde_json::{Value, json};

/// The folder of one test, which holds the program's per-user folders and the test's files. It
/// goes to the recycle bin when the test ends.
struct Folder(PathBuf);

impl Folder {
    fn new(test: &str) -> Folder {
        let name = format!("vulcan-serve-{test}-{}", std::process::id());
        let root = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&root).unwrap();
        Folder(root)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    /// How many working folders the runs of the program have left.
    fn runs(&self) -> usize {
        let found = find(&self.0, "recovery").expect("the program made its data folder");
        let entries = std::fs::read_dir(found).unwrap();
        entries
            .filter(|entry| entry.as_ref().unwrap().path().is_dir())
            .count()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = trash::delete(&self.0);
    }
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
        Served { program, client }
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

    async fn project(&self) -> Value {
        self.call("read_project", json!({})).await
    }

    async fn history(&self) -> Value {
        self.call("read_history", json!({})).await
    }

    /// Sends Ctrl+C and waits until the program has ended in order.
    fn stop(mut self) {
        interrupt(self.program.0.id());
        let until = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(status) = self.program.0.try_wait().unwrap() {
                assert!(status.success(), "{status}");
                return;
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

/// Writes the tetrahedron of `size` as a binary STL file.
fn write_stl(path: &Path, size: [f64; 3]) {
    let faces = common::tetrahedron(size);
    let mut bytes = vec![0_u8; 80];
    bytes.extend(u32::try_from(faces.len()).unwrap().to_le_bytes());
    for face in faces {
        bytes.extend([0_u8; 12]);
        for value in face.into_iter().flatten() {
            bytes.extend((value as f32).to_le_bytes());
        }
        bytes.extend([0_u8; 2]);
    }
    std::fs::write(path, bytes).unwrap();
}

/// Checks that the binary STL file at `path` has the corners `expected`, in any order, each
/// within 1e-4 mm.
fn assert_corners(path: &Path, mut expected: Vec<[f64; 3]>) {
    let bytes = std::fs::read(path).unwrap();
    let corners = bytes[84..].as_chunks::<50>().0.iter().flat_map(|face| {
        face[12..48].as_chunks::<12>().0.iter().map(|corner| {
            let at = |i: usize| f32::from_le_bytes(corner[4 * i..4 * i + 4].try_into().unwrap());
            [0, 1, 2].map(|i| f64::from(at(i)))
        })
    });
    for corner in corners {
        let near = |wanted: &[f64; 3]| (0..3).all(|i| (wanted[i] - corner[i]).abs() <= 1e-4);
        let found = expected.iter().position(near);
        let found = found.unwrap_or_else(|| panic!("an unexpected corner {corner:?}"));
        expected.swap_remove(found);
    }
    assert!(expected.is_empty(), "missing corners: {expected:?}");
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
    assert_eq!(project["shown"], json!([{ "model": 4, "step": 9 }]));
}

#[tokio::test]
async fn the_whole_session_runs_over_mcp() {
    let folder = Folder::new("session");
    let (first, second) = (folder.file("first.stl"), folder.file("second.stl"));
    let replacement = folder.file("replacement.stl");
    write_stl(&first, common::FIRST);
    write_stl(&second, common::SECOND);
    write_stl(&replacement, common::REPLACEMENT);
    let (saved, export) = (folder.file("kit.vulcan"), folder.file("kit.stl"));
    let export_group = json!({ "path": { "path": export }, "models": { "refs": [8] } });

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

    served.run("file.export_stl", export_group.clone()).await;
    assert_corners(&export, common::exported(common::FIRST));

    let replace = json!({ "step": { "ref": 2 }, "path": { "path": replacement } });
    served.run("step.replace_file", replace).await;
    served.run("file.export_stl", export_group).await;
    assert_corners(&export, common::exported(common::REPLACEMENT));

    served.stop();
    assert_eq!(folder.runs(), 0, "closing removes the working folder");

    let served = Served::start(&folder, Some(&saved)).await;
    assert_records(&served.project().await);
    served.stop();
}

#[tokio::test]
async fn a_killed_program_is_recovered_at_the_next_start() {
    let folder = Folder::new("recovery");
    let first = folder.file("first.stl");
    write_stl(&first, common::FIRST);

    let served = Served::start(&folder, None).await;
    let paths = json!({ "list": [{ "path": first }] });
    served
        .run("file.import_stl", json!({ "paths": paths }))
        .await;
    let rename = json!({ "object": { "ref": 4 }, "name": { "text": "Kept" } });
    served.run("object.rename", rename).await;
    let before = served.project().await;
    let history = served.history().await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    drop(served);

    let served = Served::start(&folder, None).await;
    let offered = served.project().await;
    let run = offered["crashed"][0]["id"]
        .as_str()
        .expect("a run to recover");
    served
        .run("file.recover", json!({ "run": { "text": run } }))
        .await;
    let after = served.project().await;
    assert_eq!(after["objects"], before["objects"]);
    assert_eq!(served.history().await, history);
    served.stop();
    assert_eq!(
        folder.runs(),
        0,
        "the recovered copy and this run's folder are gone"
    );
}
