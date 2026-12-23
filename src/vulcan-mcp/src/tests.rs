// SPDX-License-Identifier: GPL-3.0-only
//! Tests of the MCP server through a plain TCP client.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use vulcan_cmd::control::json::functions;
use vulcan_cmd::control::server::{RemoteServer, RemoteServerError};
use vulcan_cmd::control::{
    ControlAnswer, ControlError, ControlQueue, ControlReply, ControlRequest, PendingCall,
    control_channel,
};

use crate::McpServer;
use crate::serve::Limits;

/// The access key of the tests; synthetic.
const KEY: &str = "test-key-0123";

/// One HTTP answer.
struct Reply {
    /// The status code.
    status: u16,
    /// The body, with any chunked framing removed.
    body: String,
}

impl Reply {
    /// The body as JSON.
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).expect("the body is JSON")
    }
}

/// Removes chunked transfer framing from `raw`.
fn dechunk(raw: &str) -> String {
    let mut rest = raw;
    let mut out = String::new();
    while let Some((size, after)) = rest.split_once("\r\n") {
        let size = usize::from_str_radix(size.trim(), 16).expect("a chunk size");
        if size == 0 {
            break;
        }
        out.push_str(&after[..size]);
        rest = &after[size + 2..];
    }
    out
}

/// Reads a whole HTTP answer from a stream the server closes after answering.
fn read_reply(stream: &mut TcpStream) -> Reply {
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).expect("the server answers");
    let raw = String::from_utf8(raw).expect("text");
    let (head, body) = raw.split_once("\r\n\r\n").expect("a header block");
    let status = head
        .split(' ')
        .nth(1)
        .expect("a status")
        .parse()
        .expect("a number");
    let body = if head
        .to_ascii_lowercase()
        .contains("transfer-encoding: chunked")
    {
        dechunk(body)
    } else {
        body.to_owned()
    };
    Reply { status, body }
}

/// Sends the request without reading its answer.
fn send(address: SocketAddr, headers: &[(&str, String)], body: &Value) -> TcpStream {
    let mut stream = TcpStream::connect(address).expect("the server listens");
    write_request(&mut stream, address, headers, body);
    stream
}

/// Writes a request to `stream`, a connection to `address`.
fn write_request(
    stream: &mut TcpStream,
    address: SocketAddr,
    headers: &[(&str, String)],
    body: &Value,
) {
    let body = body.to_string();
    let mut text = format!(
        "POST /mcp HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nContent-Length: {}\r\n",
        body.len()
    );
    for (name, value) in headers {
        text.push_str(&format!("{name}: {value}\r\n"));
    }
    text.push_str("\r\n");
    text.push_str(&body);
    stream
        .write_all(text.as_bytes())
        .expect("the request is sent");
}

/// The headers of an authorised request.
fn bearer(key: &str) -> Vec<(&'static str, String)> {
    vec![("Authorization", format!("Bearer {key}"))]
}

/// A JSON-RPC call of `method`.
fn rpc(method: &str, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params })
}

/// A `tools/call` of `name`.
fn tool_call(name: &str, arguments: Value) -> Value {
    rpc(
        "tools/call",
        json!({ "name": name, "arguments": arguments }),
    )
}

/// Sends an authorised request and reads its answer.
fn ask(address: SocketAddr, body: &Value) -> Reply {
    read_reply(&mut send(address, &bearer(KEY), body))
}

/// Plays the interface thread: answers each call with `answer`, or holds it when that returns
/// `None` until `release` is set.
struct Interface {
    /// How many calls the queue handed over.
    seen: Arc<AtomicUsize>,
    /// How many times a release of held input was asked for.
    releases: Arc<AtomicUsize>,
    /// Answers every held call when set.
    release: Arc<AtomicBool>,
    /// Ends the loop when set.
    end: Arc<AtomicBool>,
    /// The loop's thread.
    thread: Option<JoinHandle<()>>,
}

impl Interface {
    /// Starts the loop over `queue`.
    fn start(
        mut queue: ControlQueue,
        answer: impl Fn(&ControlRequest) -> Option<ControlReply> + Send + 'static,
    ) -> Interface {
        let seen = Arc::new(AtomicUsize::new(0));
        let releases = Arc::new(AtomicUsize::new(0));
        let release = Arc::new(AtomicBool::new(false));
        let end = Arc::new(AtomicBool::new(false));
        let thread = {
            let (seen, releases, release, end) = (
                Arc::clone(&seen),
                Arc::clone(&releases),
                Arc::clone(&release),
                Arc::clone(&end),
            );
            std::thread::spawn(move || {
                let mut held: Vec<PendingCall> = Vec::new();
                while !end.load(Ordering::SeqCst) {
                    for call in queue.take() {
                        seen.fetch_add(1, Ordering::SeqCst);
                        match answer(&call.request) {
                            Some(reply) => (call.on_reply)(reply),
                            None => held.push(call),
                        }
                    }
                    if release.load(Ordering::SeqCst) {
                        for call in held.drain(..) {
                            (call.on_reply)(Ok(ControlAnswer::Done));
                        }
                    }
                    if queue.take_release_held() {
                        releases.fetch_add(1, Ordering::SeqCst);
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
            })
        };
        Interface {
            seen,
            releases,
            release,
            end,
            thread: Some(thread),
        }
    }

    /// How many calls reached the queue.
    fn calls_seen(&self) -> usize {
        self.seen.load(Ordering::SeqCst)
    }
}

impl Drop for Interface {
    /// Ends the loop.
    fn drop(&mut self) {
        self.end.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// An interface that answers every call with an empty command list.
fn listing_interface(queue: ControlQueue) -> Interface {
    Interface::start(queue, |_| Some(Ok(ControlAnswer::Commands(Vec::new()))))
}

/// Starts a server on the ports `first` to `last`.
fn started(first: u16, last: u16) -> (McpServer, SocketAddr, Interface) {
    let (handle, queue) = control_channel();
    let mut server = McpServer::new();
    let address = server
        .start_in(KEY, handle, first, last)
        .expect("a port is free");
    (server, address, listing_interface(queue))
}

#[test]
fn a_call_without_the_key_or_with_a_wrong_one_is_refused() {
    let (_server, address, interface) = started(47640, 47649);
    let body = tool_call("list_commands", json!({}));
    let no_key = read_reply(&mut send(address, &[], &body));
    let wrong_key = read_reply(&mut send(address, &bearer("wrong"), &body));
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(
        (no_key.status, wrong_key.status, interface.calls_seen()),
        (401, 401, 0)
    );
    assert!(no_key.body.is_empty() && wrong_key.body.is_empty());
}

#[test]
fn a_call_from_a_web_page_is_refused_even_with_the_key() {
    let (_server, address, interface) = started(47650, 47659);
    let mut headers = bearer(KEY);
    headers.push(("Origin", "https://example.com".to_owned()));
    let page = read_reply(&mut send(
        address,
        &headers,
        &tool_call("list_commands", json!({})),
    ));
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!((page.status, interface.calls_seen()), (403, 0));
}

#[test]
fn every_function_is_listed_and_a_call_reaches_the_queue() {
    let (_server, address, interface) = started(47660, 47669);
    let listed = ask(address, &rpc("tools/list", json!({}))).json();
    let listed: Vec<String> = listed["result"]["tools"]
        .as_array()
        .expect("a tool list")
        .iter()
        .map(|tool| tool["name"].as_str().expect("a name").to_owned())
        .collect();
    let expected: Vec<&str> = functions().iter().map(|function| function.name).collect();
    assert_eq!(listed, expected);
    let answer = ask(address, &tool_call("list_commands", json!({}))).json();
    assert_eq!(
        answer["result"]["structuredContent"],
        ControlAnswer::Commands(Vec::new()).to_json()
    );
    assert_eq!(interface.calls_seen(), 1);
}

#[test]
fn a_refusal_is_a_tool_error_with_its_text() {
    let (handle, queue) = control_channel();
    let mut server = McpServer::new();
    let address = server.start_in(KEY, handle, 47670, 47679).expect("free");
    let _interface = Interface::start(queue, |_| {
        Some(Err(ControlError::Refused("The button is covered".into())))
    });
    let answer = ask(address, &tool_call("list_commands", json!({}))).json();
    let text = answer["result"]["content"][0]["text"].as_str();
    assert_eq!(
        (answer["result"]["isError"].as_bool(), text),
        (Some(true), Some("The button is covered"))
    );
}

#[test]
fn a_picture_is_also_an_image_block() {
    let (handle, queue) = control_channel();
    let mut server = McpServer::new();
    let address = server.start_in(KEY, handle, 47680, 47689).expect("free");
    let _interface = Interface::start(queue, |_| {
        Some(Ok(ControlAnswer::Picture(vulcan_cmd::control::Picture {
            width: 1,
            height: 1,
            png: vec![1, 2, 3],
        })))
    });
    let answer = ask(address, &tool_call("picture", json!({}))).json();
    let blocks = &answer["result"]["content"];
    assert_eq!(
        (
            &answer["result"]["structuredContent"],
            blocks[1]["type"].as_str(),
            blocks[1]["mimeType"].as_str(),
            blocks[1]["data"].as_str(),
        ),
        (
            &json!({ "width": 1, "height": 1 }),
            Some("image"),
            Some("image/png"),
            Some("AQID")
        )
    );
}

#[test]
fn a_waiting_call_does_not_hold_up_another_caller() {
    let (handle, queue) = control_channel();
    let mut server = McpServer::new();
    let address = server.start_in(KEY, handle, 47690, 47699).expect("free");
    let interface = Interface::start(queue, |request| match request {
        ControlRequest::Wait { .. } => None,
        _ => Some(Ok(ControlAnswer::Done)),
    });
    let waiting = send(
        address,
        &bearer(KEY),
        &tool_call("wait", json!({ "until": "input_drawn" })),
    );
    while interface.calls_seen() == 0 {
        std::thread::sleep(Duration::from_millis(2));
    }
    let second = ask(address, &tool_call("list_tools", json!({})));
    let second_answered_first = second.status == 200 && interface.calls_seen() == 2;
    interface.release.store(true, Ordering::SeqCst);
    let mut waiting = waiting;
    let first = read_reply(&mut waiting);
    assert!(second_answered_first);
    assert_eq!(first.status, 200);
}

#[test]
fn a_taken_port_moves_to_the_next_and_ten_taken_ports_are_named() {
    let (handle, _queue) = control_channel();
    let mut first = McpServer::new();
    let mut second = McpServer::new();
    let first_address = first
        .start_in(KEY, handle.clone(), 47700, 47709)
        .expect("free");
    let second_address = second
        .start_in(KEY, handle.clone(), 47700, 47709)
        .expect("free");
    assert_ne!(second_address.port(), first_address.port());
    first.stop();
    second.stop();
    let held: Vec<TcpListener> = (47710..=47719)
        .map(|port| TcpListener::bind(("127.0.0.1", port)).expect("free"))
        .collect();
    let mut full = McpServer::new();
    assert_eq!(
        full.start_in(KEY, handle, 47710, 47719),
        Err(RemoteServerError::NoFreePort {
            first: 47710,
            last: 47719
        })
    );
    drop(held);
}

#[test]
fn timed_a_connection_closed_during_a_call_releases_what_was_held() {
    let (handle, queue) = control_channel();
    let mut server = McpServer::new();
    let address = server.start_in(KEY, handle, 47720, 47729).expect("free");
    let interface = Interface::start(queue, |_| None);
    let stream = send(
        address,
        &bearer(KEY),
        &tool_call("wait", json!({ "until": "input_drawn" })),
    );
    while interface.calls_seen() == 0 {
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(interface.releases.load(Ordering::SeqCst), 0);
    drop(stream);
    let started = Instant::now();
    while interface.releases.load(Ordering::SeqCst) == 0
        && started.elapsed() < Duration::from_secs(5)
    {
        std::thread::sleep(Duration::from_millis(5));
    }
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(interface.releases.load(Ordering::SeqCst), 1);
}

#[test]
fn timed_a_call_answered_after_its_connection_closed_releases_again() {
    let (handle, queue) = control_channel();
    let mut server = McpServer::new();
    let address = server.start_in(KEY, handle, 47760, 47769).expect("free");
    let interface = Interface::start(queue, |_| None);
    let stream = send(
        address,
        &bearer(KEY),
        &tool_call("mouse", json!({ "press": { "at": [1.0, 2.0] } })),
    );
    while interface.calls_seen() == 0 {
        std::thread::sleep(Duration::from_millis(2));
    }
    drop(stream);
    let started = Instant::now();
    while interface.releases.load(Ordering::SeqCst) == 0
        && started.elapsed() < Duration::from_secs(5)
    {
        std::thread::sleep(Duration::from_millis(5));
    }
    interface.release.store(true, Ordering::SeqCst);
    while interface.releases.load(Ordering::SeqCst) < 2
        && started.elapsed() < Duration::from_secs(5)
    {
        std::thread::sleep(Duration::from_millis(5));
    }
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(interface.releases.load(Ordering::SeqCst), 2);
}

#[test]
fn a_connection_that_ends_after_its_answer_releases_nothing() {
    let (_server, address, interface) = started(47730, 47739);
    let answer = ask(address, &tool_call("list_commands", json!({})));
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(
        (answer.status, interface.releases.load(Ordering::SeqCst)),
        (200, 0)
    );
}

#[test]
fn timed_stopping_frees_the_port_and_ends_a_running_call() {
    let (handle, queue) = control_channel();
    let mut server = McpServer::new();
    let address = server.start_in(KEY, handle, 47740, 47749).expect("free");
    let interface = Interface::start(queue, |_| None);
    let mut running_call = send(
        address,
        &bearer(KEY),
        &tool_call("wait", json!({ "until": "input_drawn" })),
    );
    while interface.calls_seen() == 0 {
        std::thread::sleep(Duration::from_millis(2));
    }
    server.stop();
    running_call
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("a timeout");
    let mut buffer = [0u8; 16];
    let closed = match running_call.read(&mut buffer) {
        Ok(0) => true,
        Ok(_) => false,
        Err(error) => !matches!(
            error.kind(),
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
        ),
    };
    assert!(TcpListener::bind(address).is_ok() && closed);
}

#[test]
fn keys_are_sixty_four_hex_digits_and_differ() {
    let server = McpServer::new();
    let (a, b) = (
        server.new_key().expect("a key"),
        server.new_key().expect("a key"),
    );
    assert!(a.len() == 64 && a.bytes().all(|byte| byte.is_ascii_hexdigit()));
    assert_ne!(a, b);
}

#[test]
fn timed_the_last_call_is_the_current_time_while_one_runs() {
    let (handle, queue) = control_channel();
    let mut server = McpServer::new();
    let address = server.start_in(KEY, handle, 47750, 47759).expect("free");
    let interface = Interface::start(queue, |request| match request {
        ControlRequest::Wait { .. } => None,
        _ => Some(Ok(ControlAnswer::Done)),
    });
    assert!(server.last_call().is_none());
    let mut waiting = send(
        address,
        &bearer(KEY),
        &tool_call("wait", json!({ "until": "input_drawn" })),
    );
    while interface.calls_seen() == 0 {
        std::thread::sleep(Duration::from_millis(2));
    }
    let during = server.last_call().expect("a call runs");
    std::thread::sleep(Duration::from_millis(30));
    let later = server.last_call().expect("a call runs");
    interface.release.store(true, Ordering::SeqCst);
    read_reply(&mut waiting);
    std::thread::sleep(Duration::from_millis(50));
    let after = server.last_call().expect("a call ended");
    std::thread::sleep(Duration::from_millis(30));
    assert!(later > during && server.last_call() == Some(after));
}

#[test]
fn a_restart_forgets_the_callers_of_the_run_before() {
    let (mut server, address, _interface) = started(47780, 47789);
    ask(address, &tool_call("list_commands", json!({})));
    std::thread::sleep(Duration::from_millis(50));
    assert!(server.last_call().is_some());
    let (handle, queue) = control_channel();
    server.start_in(KEY, handle, 47790, 47799).expect("free");
    let _interface = listing_interface(queue);
    assert!(server.last_call().is_none());
}

#[test]
fn the_server_introduces_itself_as_vulcan_with_the_program_version() {
    let (_server, address, _interface) = started(47770, 47779);
    let reply = ask(
        address,
        &rpc(
            "initialize",
            json!({
                "protocolVersion": "2025-03-26",
                "capabilities": {},
                "clientInfo": { "name": "test", "version": "1" }
            }),
        ),
    );
    let info = &reply.json()["result"]["serverInfo"];
    assert_eq!(info["name"], "Vulcan Slicer");
    assert_eq!(info["version"], env!("CARGO_PKG_VERSION"));
}

/// Whether the server has closed `stream` within 5 s, and how long that took. A read that times
/// out means the connection is still open.
fn closed_within_five_seconds(stream: &mut TcpStream) -> (bool, Duration) {
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("a timeout");
    let started = Instant::now();
    let mut buffer = [0u8; 16];
    let closed = match stream.read(&mut buffer) {
        Ok(0) => true,
        Ok(_) => false,
        Err(error) => !matches!(
            error.kind(),
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
        ),
    };
    (closed, started.elapsed())
}

#[test]
fn timed_the_sixty_fifth_connection_is_closed_and_the_others_go_on_working() {
    let (_server, address, _interface) = started(47800, 47809);
    let mut held: Vec<TcpStream> = (0..64)
        .map(|_| TcpStream::connect(address).expect("the server listens"))
        .collect();
    let mut extra = TcpStream::connect(address).expect("the backlog takes it");
    let (closed, _) = closed_within_five_seconds(&mut extra);
    assert!(closed, "the connection over the limit is closed");
    let mut first = held.remove(0);
    write_request(
        &mut first,
        address,
        &bearer(KEY),
        &tool_call("list_commands", json!({})),
    );
    assert_eq!(read_reply(&mut first).status, 200);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(
        ask(address, &tool_call("list_commands", json!({}))).status,
        200
    );
}

#[test]
fn timed_a_connection_that_sends_nothing_is_closed_after_the_idle_time() {
    let (handle, queue) = control_channel();
    let mut server = McpServer::new();
    let limits = Limits {
        idle: Duration::from_millis(300),
        ..Limits::default()
    };
    let address = server
        .start_limited(KEY, handle, 47810, 47819, limits)
        .expect("free");
    let _interface = listing_interface(queue);
    let mut silent = TcpStream::connect(address).expect("the server listens");
    let (closed, waited) = closed_within_five_seconds(&mut silent);
    assert!(closed && waited >= Duration::from_millis(250), "{waited:?}");
}

#[test]
fn timed_a_call_that_runs_longer_than_the_idle_time_is_not_cut_off() {
    let (handle, queue) = control_channel();
    let mut server = McpServer::new();
    let limits = Limits {
        idle: Duration::from_millis(300),
        ..Limits::default()
    };
    let address = server
        .start_limited(KEY, handle, 47820, 47829, limits)
        .expect("free");
    let interface = Interface::start(queue, |_| None);
    let mut waiting = send(
        address,
        &bearer(KEY),
        &tool_call("wait", json!({ "until": "input_drawn" })),
    );
    while interface.calls_seen() == 0 {
        std::thread::sleep(Duration::from_millis(2));
    }
    std::thread::sleep(Duration::from_millis(1000));
    interface.release.store(true, Ordering::SeqCst);
    assert_eq!(read_reply(&mut waiting).status, 200);
}
