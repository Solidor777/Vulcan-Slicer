// SPDX-License-Identifier: AGPL-3.0-only
//! The program without a window: an engine, the MCP server and the loop that joins them.

use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tokio::sync::Notify;
use vulcan_cmd::control::server::{RemoteServer, endpoint_url};
use vulcan_cmd::control::{ControlError, ControlQueue, control_channel};
use vulcan_cmd::engine::{Engine, EngineConfig, Ran};
use vulcan_cmd::{CommandId, JobState, ParamName, ParamValues, Value};
use vulcan_mcp::McpServer;
use vulcan_ui::ViewPictures;

/// The file in the data folder that holds the access key.
const KEY_FILE: &str = "serve.key";

/// Serves the control functions until Ctrl+C, with the data folder `data`, starting with the
/// project in `project` or else a new one. The error is one sentence for a person.
pub(crate) fn serve(data: &Path, project: Option<PathBuf>) -> Result<(), String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("The program could not start: {error}."))?;
    let mut engine = Engine::new(EngineConfig {
        data: data.to_owned(),
        pool: Default::default(),
        memory_limit_bytes: None,
        mods: Vec::new(),
        steps: Vec::new(),
        pictures: Some(Arc::new(ViewPictures::default())),
    })
    .map_err(|error| error.to_string())?;
    let wake = Arc::new(Notify::new());
    let waker = Arc::clone(&wake);
    engine.set_waker(move || waker.notify_one());
    let served = runtime.block_on(async {
        if let Some(path) = project {
            open(&mut engine, &wake, path).await?;
        }
        run(&mut engine, &wake, &data.join(KEY_FILE)).await
    });
    let closed = match engine.close_keeping_changes() {
        Ok(true) => writeln!(
            std::io::stdout().lock(),
            "Unsaved changes are kept: the next start offers them for recovery."
        )
        .map_err(|error| format!("The kept changes could not be reported: {error}.")),
        Ok(false) => Ok(()),
        Err(error) => Err(error.to_string()),
    };
    served.and(closed)
}

/// Opens the project in `path` and waits until it is read.
async fn open(engine: &mut Engine, wake: &Notify, path: PathBuf) -> Result<(), String> {
    let command = CommandId::parse("file.open").expect("a built-in command id is valid");
    let setting = ParamName::new("path").expect("a built-in parameter name is valid");
    let settings = ParamValues::from([(setting, Value::Path(path))]);
    let ran = engine
        .run(&command, &settings, None)
        .map_err(|error| engine.session().registry().text(&error.message()))?;
    let Ran::Job(id) = ran else {
        return Ok(());
    };
    loop {
        engine.pump();
        let job = engine.jobs().iter().find(|job| job.id == id);
        match job.map(|job| &job.state) {
            Some(JobState::Running) => wake.notified().await,
            Some(JobState::Failed(why)) => return Err(engine.session().registry().text(why)),
            _ => return Ok(()),
        }
    }
}

/// Starts the MCP server, prints where it listens and which file holds the key, and answers its
/// calls until Ctrl+C.
async fn run(engine: &mut Engine, wake: &Arc<Notify>, key_file: &Path) -> Result<(), String> {
    let mut server = McpServer::new();
    let (key, replaced) = access_key(&server, key_file)?;
    let (calls, mut queue) = control_channel();
    let waker = Arc::clone(wake);
    queue.set_waker(move || waker.notify_one());
    let address = server
        .start(&key, calls)
        .map_err(|error| format!("The server could not start: {error}."))?;
    writeln!(
        std::io::stdout().lock(),
        "Listening on {}\nThe access key is in {}",
        endpoint_url(address),
        key_file.display()
    )
    .map_err(|error| format!("The address could not be printed: {error}."))?;
    if replaced {
        writeln!(
            std::io::stdout().lock(),
            "The key file did not hold a valid key, so a new key replaced its content."
        )
        .map_err(|error| format!("The new key could not be reported: {error}."))?;
    }

    let mut stop = std::pin::pin!(tokio::signal::ctrl_c());
    loop {
        answer(engine, &mut queue);
        engine.pump();
        tokio::select! {
            signal = &mut stop => {
                server.stop();
                return signal.map_err(|error| format!("Ctrl+C could not be awaited: {error}."));
            }
            () = wake.notified() => {}
        }
    }
}

/// Answers the pending calls. A call that needs a window is refused.
fn answer(engine: &mut Engine, queue: &mut ControlQueue) {
    for call in queue.take() {
        if let Some(call) = engine.answer(call) {
            let refusal = ControlError::Refused("No window is open.".to_owned());
            (call.on_reply)(Err(refusal));
        }
    }
}

/// The key in `file`, without the space or line break an editor may have added around it. A new
/// key is made when the file does not exist or holds no whole key, as after a write that stopped
/// half way. The file is left holding the key and nothing else, for a client to read. True when
/// the new key replaced what an existing file held.
fn access_key(server: &McpServer, file: &Path) -> Result<(String, bool), String> {
    let replaced = match std::fs::read(file) {
        Ok(found) => {
            if let Some(key) = whole_key(found.trim_ascii()) {
                if found != key.as_bytes() {
                    write_private(file, &key).map_err(|error| unsaved_key(&error))?;
                }
                return Ok((key, false));
            }
            true
        }
        Err(error) if error.kind() == ErrorKind::NotFound => false,
        Err(error) => return Err(format!("The access key could not be read: {error}.")),
    };
    let key = server
        .new_key()
        .map_err(|error| format!("No access key could be made: {error}."))?;
    write_private(file, &key).map_err(|error| unsaved_key(&error))?;
    Ok((key, replaced))
}

fn unsaved_key(error: &std::io::Error) -> String {
    format!("The access key could not be saved: {error}.")
}

/// The key that `found` holds, when `found` is exactly one: 64 hexadecimal digits.
fn whole_key(found: &[u8]) -> Option<String> {
    let is_key = found.len() == 64 && found.iter().all(u8::is_ascii_hexdigit);
    is_key.then(|| found.iter().map(|&byte| char::from(byte)).collect())
}

/// Writes `text` to `file`. On Unix only its owner can read a file this makes; on Windows the
/// folder of the user's application data sees to that.
fn write_private(file: &Path, text: &str) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(file)?.write_all(text.as_bytes())
}
