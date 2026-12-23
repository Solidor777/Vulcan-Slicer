// SPDX-License-Identifier: GPL-3.0-only
//! The server: a hyper listener on 127.0.0.1 that checks the access key, then hands each request
//! to rmcp's streamable HTTP service, whose tool calls become control requests.
//!
//! Implicit coupling: a caller that closes its connection during a call does not cancel the call
//! inside rmcp, so the server watches the end of each connection itself and asks the program to
//! release whatever input the caller still held.

use std::convert::Infallible;
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use base64::Engine as _;
use http_body_util::{BodyExt, Empty, combinators::BoxBody};
use hyper::body::{Bytes, Incoming};
use hyper::http::HeaderMap;
use hyper::http::request::Parts;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use rmcp::ErrorData;
use rmcp::ServerHandler;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::{RequestContext, RoleServer};
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use serde_json::Value as Json;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, oneshot};
use vulcan_cmd::control::json::{functions, request_from_json};
use vulcan_cmd::control::server::{MCP_PATH, RemoteServer, RemoteServerError};
use vulcan_cmd::control::{ControlAnswer, ControlHandle, ControlRequest};

/// The first port tried.
const FIRST_PORT: u16 = 47640;

/// The last port tried.
const LAST_PORT: u16 = 47649;

/// The name the server gives itself to callers.
const SERVER_NAME: &str = "Vulcan Slicer";

/// The most connections held at once; one more is closed as soon as it is accepted.
const MAX_CONNECTIONS: usize = 64;

/// How long a connection that has no call running may send nothing before it is closed: 30 s.
/// Only the wait for a request's head counts; a request whose body stops halfway is not closed.
const IDLE_TIMEOUT: Duration = Duration::from_secs(30);

/// The limits a server keeps on the connections it holds.
#[derive(Clone, Copy)]
pub(crate) struct Limits {
    /// The most connections held at once.
    pub(crate) connections: usize,
    /// How long a connection with no call running may stay silent before it is closed.
    pub(crate) idle: Duration,
}

impl Default for Limits {
    /// The limits of a running program: 64 connections, 30 s of silence.
    fn default() -> Limits {
        Limits {
            connections: MAX_CONNECTIONS,
            idle: IDLE_TIMEOUT,
        }
    }
}

/// The text of a tool error when the program drops a call without answering it.
const CLOSING: &str = "Vulcan Slicer is closing or remote control was turned off";

/// The response body type of every answer: rmcp's own, so one function serves both sources.
type Body = BoxBody<Bytes, Infallible>;

/// When calls came in and whether one is running.
#[derive(Default)]
struct CallClock {
    /// How many authenticated requests are being answered now.
    running: AtomicUsize,
    /// When the last authenticated request ended.
    last: Mutex<Option<Instant>>,
}

impl CallClock {
    /// Locks `last`; a holder that panicked leaves a plain value behind.
    fn last(&self) -> MutexGuard<'_, Option<Instant>> {
        self.last
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Notes that a request started; the returned guard notes its end.
    fn begin(self: &Arc<Self>) -> ClockGuard {
        self.running.fetch_add(1, Ordering::SeqCst);
        *self.last() = Some(Instant::now());
        ClockGuard(Arc::clone(self))
    }

    /// The current time while a request runs, else when the last one came in.
    fn last_call(&self) -> Option<Instant> {
        if self.running.load(Ordering::SeqCst) > 0 {
            Some(Instant::now())
        } else {
            *self.last()
        }
    }
}

/// Ends a request in the `CallClock` when dropped.
struct ClockGuard(Arc<CallClock>);

impl Drop for ClockGuard {
    /// Counts the request out and stamps its end time.
    fn drop(&mut self) {
        self.0.running.fetch_sub(1, Ordering::SeqCst);
        *self.0.last() = Some(Instant::now());
    }
}

/// The control calls of one connection that have no answer yet, and whether the connection has
/// ended. A call is counted until the program answers or drops it. It outlives its connection, so
/// the count is above zero when the connection ends first. A mouse or key call that finishes after
/// that asks for a release again, so its press or key-down is not left held.
#[derive(Clone, Default)]
struct ConnectionCalls(Arc<ConnectionState>);

/// The shared state behind `ConnectionCalls`.
#[derive(Default)]
struct ConnectionState {
    /// Calls sent to the program and not yet answered.
    open: AtomicUsize,
    /// Set when the connection has ended.
    ended: AtomicBool,
}

/// What every connection shares.
struct Shared {
    /// The access key.
    key: String,
    /// Where control calls go.
    calls: ControlHandle,
    /// The server's call clock.
    clock: Arc<CallClock>,
    /// How long a connection with no call running may stay silent.
    idle: Duration,
    /// The MCP service every authorised request goes to.
    mcp: StreamableHttpService<Bridge, LocalSessionManager>,
}

/// The MCP handler: one tool per control function.
struct Bridge {
    /// Where control calls go.
    calls: ControlHandle,
}

/// The tool every control function becomes.
fn tools() -> Vec<Tool> {
    functions()
        .into_iter()
        .map(|function| {
            let schema = function
                .input_schema
                .as_object()
                .cloned()
                .unwrap_or_default();
            Tool::new(function.name, function.description, Arc::new(schema))
        })
        .collect()
}

/// A tool error with `text`.
fn refusal(text: impl Into<String>) -> Result<CallToolResponse, ErrorData> {
    Ok(CallToolResult::error(vec![ContentBlock::text(text)]).into())
}

/// The result of a call: the structured answer, its text form, and for a picture the PNG as an
/// image block.
fn answer_result(answer: &ControlAnswer) -> Result<CallToolResponse, ErrorData> {
    let json = answer.to_json();
    let mut content = vec![ContentBlock::text(json.to_string())];
    if let ControlAnswer::Picture(picture) = answer {
        let data = base64::engine::general_purpose::STANDARD.encode(&picture.png);
        content.push(ContentBlock::image(data, "image/png"));
    }
    let mut result = CallToolResult::success(content);
    result.structured_content = Some(json);
    Ok(result.into())
}

impl ServerHandler for Bridge {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(SERVER_NAME, env!("CARGO_PKG_VERSION")))
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(tools()))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let arguments = Json::Object(request.arguments.unwrap_or_default());
        let call = match request_from_json(&request.name, &arguments) {
            Ok(call) => call,
            Err(error) => return refusal(error.to_string()),
        };
        let open = context
            .extensions
            .get::<Parts>()
            .and_then(|parts| parts.extensions.get::<ConnectionCalls>())
            .cloned();
        if let Some(open) = &open {
            open.0.open.fetch_add(1, Ordering::SeqCst);
        }
        let can_hold = matches!(call, ControlRequest::Mouse { .. } | ControlRequest::Keys(_));
        let (sender, receiver) = oneshot::channel();
        self.calls.send(call, move |reply| {
            let _ = sender.send(reply);
        });
        let reply = receiver.await;
        if let Some(open) = &open {
            open.0.open.fetch_sub(1, Ordering::SeqCst);
            if can_hold && open.0.ended.load(Ordering::SeqCst) {
                self.calls.release_held();
            }
        }
        match reply {
            Ok(Ok(answer)) => answer_result(&answer),
            Ok(Err(error)) => refusal(error.to_string()),
            Err(_) => refusal(CLOSING),
        }
    }
}

/// Whether two byte strings are equal, in time that depends only on the length of `key`.
fn same_bytes(given: &[u8], key: &[u8]) -> bool {
    let mut difference = given.len() ^ key.len();
    for (at, expected) in key.iter().enumerate() {
        difference |= usize::from(expected ^ given.get(at).copied().unwrap_or(0));
    }
    difference == 0
}

/// Whether the headers carry `Authorization: Bearer <key>`.
fn has_key(headers: &HeaderMap, key: &str) -> bool {
    headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .is_some_and(|given| same_bytes(given.as_bytes(), key.as_bytes()))
}

/// An answer with a status and no body.
fn status_only(status: StatusCode) -> Response<Body> {
    let mut response = Response::new(Empty::<Bytes>::new().boxed());
    *response.status_mut() = status;
    response
}

/// Answers one request: the key is checked before rmcp sees it.
async fn respond(
    shared: &Shared,
    connection: &ConnectionCalls,
    mut request: Request<Incoming>,
) -> Response<Body> {
    if !has_key(request.headers(), &shared.key) {
        return status_only(StatusCode::UNAUTHORIZED);
    }
    if request.uri().path() != MCP_PATH {
        return status_only(StatusCode::NOT_FOUND);
    }
    let _running = shared.clock.begin();
    request.extensions_mut().insert(connection.clone());
    shared.mcp.handle(request).await
}

/// Serves one connection, and asks the program to release held input when the connection ends
/// while a call has no answer; `call_tool` asks again when such a call is answered later.
///
/// Hyper reads the next request head only while no call runs on the connection, and closes the
/// connection when no head has arrived within `Shared::idle`; `permit` is held until then.
async fn serve_connection(
    stream: tokio::net::TcpStream,
    shared: Arc<Shared>,
    permit: OwnedSemaphorePermit,
) {
    let connection = ConnectionCalls::default();
    let service = service_fn({
        let shared = Arc::clone(&shared);
        let connection = connection.clone();
        move |request| {
            let shared = Arc::clone(&shared);
            let connection = connection.clone();
            async move { Ok::<_, Infallible>(respond(&shared, &connection, request).await) }
        }
    });
    let _ = hyper::server::conn::http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(shared.idle)
        .serve_connection(TokioIo::new(stream), service)
        .await;
    drop(permit);
    connection.0.ended.store(true, Ordering::SeqCst);
    if connection.0.open.load(Ordering::SeqCst) > 0 {
        shared.calls.release_held();
    }
}

/// Accepts connections until `stop` fires or its sender is dropped.
async fn serve(
    listener: TcpListener,
    key: String,
    calls: ControlHandle,
    clock: Arc<CallClock>,
    limits: Limits,
    mut stop: oneshot::Receiver<()>,
) {
    let listener = match tokio::net::TcpListener::from_std(listener) {
        Ok(listener) => listener,
        Err(error) => {
            tracing::error!("the MCP listener could not start: {error}");
            return;
        }
    };
    let make = {
        let calls = calls.clone();
        move || {
            Ok::<_, std::io::Error>(Bridge {
                calls: calls.clone(),
            })
        }
    };
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .enforce_origin_validation();
    let shared = Arc::new(Shared {
        key,
        calls,
        clock,
        idle: limits.idle,
        mcp: StreamableHttpService::new(make, Arc::new(LocalSessionManager::default()), config),
    });
    let permits = Arc::new(Semaphore::new(limits.connections));
    loop {
        tokio::select! {
            _ = &mut stop => return,
            accepted = listener.accept() => match accepted {
                Ok((stream, _)) => match Arc::clone(&permits).try_acquire_owned() {
                    Ok(permit) => {
                        tokio::spawn(serve_connection(stream, Arc::clone(&shared), permit));
                    }
                    Err(_) => drop(stream),
                },
                Err(error) => tracing::warn!("the MCP listener did not accept: {error}"),
            },
        }
    }
}

/// A running server: its thread and the way to stop it.
struct Running {
    /// Tells the accept loop to end.
    stop: oneshot::Sender<()>,
    /// The thread that owns the runtime.
    thread: JoinHandle<()>,
}

/// The MCP server: serves the control functions as MCP tools on a local port.
#[derive(Default)]
pub struct McpServer {
    /// The running server, when started.
    running: Option<Running>,
    /// The call clock, shared with the running server.
    clock: Arc<CallClock>,
}

impl McpServer {
    /// A server that is not started.
    pub fn new() -> McpServer {
        McpServer::default()
    }

    /// Starts on the first free port from `first` to `last`, with the default limits.
    pub(crate) fn start_in(
        &mut self,
        key: &str,
        calls: ControlHandle,
        first: u16,
        last: u16,
    ) -> Result<SocketAddr, RemoteServerError> {
        self.start_limited(key, calls, first, last, Limits::default())
    }

    /// Starts on the first free port from `first` to `last`, keeping to `limits`.
    pub(crate) fn start_limited(
        &mut self,
        key: &str,
        calls: ControlHandle,
        first: u16,
        last: u16,
        limits: Limits,
    ) -> Result<SocketAddr, RemoteServerError> {
        self.stop();
        *self.clock.last() = None;
        let listener = (first..=last)
            .find_map(|port| TcpListener::bind((Ipv4Addr::LOCALHOST, port)).ok())
            .ok_or(RemoteServerError::NoFreePort { first, last })?;
        listener
            .set_nonblocking(true)
            .map_err(|error| RemoteServerError::Failed(error.to_string()))?;
        let address = listener
            .local_addr()
            .map_err(|error| RemoteServerError::Failed(error.to_string()))?;
        let (stop, stopped) = oneshot::channel();
        let key = key.to_owned();
        let clock = Arc::clone(&self.clock);
        let thread = std::thread::Builder::new()
            .name("vulcan-mcp".to_owned())
            .spawn(move || {
                match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => {
                        runtime.block_on(serve(listener, key, calls, clock, limits, stopped))
                    }
                    Err(error) => tracing::error!("the MCP runtime could not start: {error}"),
                }
            })
            .map_err(|error| RemoteServerError::Failed(error.to_string()))?;
        self.running = Some(Running { stop, thread });
        Ok(address)
    }
}

impl RemoteServer for McpServer {
    fn new_key(&self) -> Result<String, RemoteServerError> {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes)
            .map_err(|error| RemoteServerError::Failed(error.to_string()))?;
        Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
    }

    fn start(&mut self, key: &str, calls: ControlHandle) -> Result<SocketAddr, RemoteServerError> {
        self.start_in(key, calls, FIRST_PORT, LAST_PORT)
    }

    fn stop(&mut self) {
        if let Some(running) = self.running.take() {
            let _ = running.stop.send(());
            let _ = running.thread.join();
        }
    }

    fn last_call(&self) -> Option<Instant> {
        self.clock.last_call()
    }
}

impl Drop for McpServer {
    /// Stops the server so its port is free.
    fn drop(&mut self) {
        self.stop();
    }
}
