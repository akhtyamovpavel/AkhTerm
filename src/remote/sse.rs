//! Multi-client Server-Sent Events (SSE) hub for AkhTerm Remote.

use std::collections::VecDeque;
use std::io::{self, Write};
use std::net::TcpStream;
use std::sync::mpsc::{self, SyncSender};
use std::sync::Mutex;
use std::thread::{self, JoinHandle};
use std::time::Duration;

pub const MAX_SSE_CLIENTS: usize = 16;
pub const MAX_REPLAY_EVENTS: usize = 128;
const SSE_CLIENT_QUEUE: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BufferedSseEvent {
    pub id: u64,
    pub event: String,
    pub data: String,
    pub pane_id: Option<String>,
}

struct SseClient {
    _id: u64,
    device_id: String,
    pane_id: Option<String>,
    tx: Option<SyncSender<Vec<u8>>>,
    writer: Option<JoinHandle<()>>,
}

impl SseClient {
    fn try_push(&self, frame: &[u8]) -> bool {
        self.tx.as_ref().is_some_and(|tx| tx.try_send(frame.to_vec()).is_ok())
    }

    fn close_and_join(mut self) {
        drop(self.tx.take());
        if let Some(handle) = self.writer.take() {
            let _ = handle.join();
        }
    }
}

fn run_sse_writer_loop(mut stream: TcpStream, rx: mpsc::Receiver<Vec<u8>>) {
    while let Ok(frame) = rx.recv() {
        if stream.write_all(&frame).and_then(|()| stream.flush()).is_err() {
            break;
        }
    }
}

fn spawn_sse_writer(stream: TcpStream) -> io::Result<(SyncSender<Vec<u8>>, JoinHandle<()>)> {
    let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(SSE_CLIENT_QUEUE);
    let handle = thread::Builder::new()
        .name("akhterm-sse-tx".into())
        .spawn(move || run_sse_writer_loop(stream, rx))?;
    Ok((tx, handle))
}

#[derive(Default)]
struct HubState {
    next_id: u64,
    next_event_id: u64,
    clients: Vec<SseClient>,
    replay_ring: VecDeque<BufferedSseEvent>,
}

#[derive(Default)]
pub struct SseHub {
    inner: Mutex<HubState>,
}

pub fn sse_handshake_headers() -> &'static str {
    "HTTP/1.1 200 OK\r\n\
     Content-Type: text/event-stream; charset=utf-8\r\n\
     Cache-Control: no-cache, no-store\r\n\
     Connection: keep-alive\r\n\
     Access-Control-Allow-Origin: *\r\n\
     X-Accel-Buffering: no\r\n\r\n"
}

pub fn format_sse_frame(event: &str, data: &str) -> String {
    let mut out = String::with_capacity(event.len() + data.len() + 24);
    out.push_str("event: ");
    out.push_str(event);
    out.push('\n');
    for line in data.lines() {
        out.push_str("data: ");
        out.push_str(line);
        out.push('\n');
    }
    if data.is_empty() {
        out.push_str("data: {}\n");
    }
    out.push('\n');
    out
}

pub fn format_sse_frame_with_id(id: u64, event: &str, data: &str) -> String {
    let body = format_sse_frame(event, data);
    let mut out = String::with_capacity(body.len() + 24);
    out.push_str("id: ");
    out.push_str(&id.to_string());
    out.push('\n');
    out.push_str(&body);
    out
}

fn push_replay_event(state: &mut HubState, event: &str, data: &str, pane_id: Option<&str>) -> u64 {
    state.next_event_id += 1;
    let id = state.next_event_id;
    state.replay_ring.push_back(BufferedSseEvent {
        id,
        event: event.to_owned(),
        data: data.to_owned(),
        pane_id: pane_id.map(str::to_owned),
    });
    while state.replay_ring.len() > MAX_REPLAY_EVENTS {
        state.replay_ring.pop_front();
    }
    id
}

fn replay_missed_frames(state: &HubState, last_event_id: u64, pane_id: Option<&str>) -> Option<Vec<String>> {
    let oldest = state.replay_ring.front()?;
    if last_event_id.saturating_add(1) < oldest.id || last_event_id > state.next_event_id {
        return None;
    }
    let frames = state
        .replay_ring
        .iter()
        .filter(|ev| ev.id > last_event_id && (ev.pane_id.is_none() || ev.pane_id.as_deref() == pane_id))
        .map(|ev| format_sse_frame_with_id(ev.id, &ev.event, &ev.data))
        .collect();
    Some(frames)
}

fn prepare_initial_frames(
    state: &HubState,
    pane_id: Option<&str>,
    last_event_id: Option<u64>,
    initial_snapshot: Option<&str>,
) -> Vec<String> {
    if let Some(last_id) = last_event_id {
        if let Some(frames) = replay_missed_frames(state, last_id, pane_id) {
            return frames;
        }
    }
    match initial_snapshot {
        Some(snap) => vec![format_sse_frame_with_id(state.next_event_id, "snapshot", snap)],
        None => Vec::new(),
    }
}

fn write_handshake_and_frames(stream: &mut TcpStream, frames: &[String]) -> io::Result<()> {
    stream.write_all(sse_handshake_headers().as_bytes())?;
    for frame in frames {
        stream.write_all(frame.as_bytes())?;
    }
    stream.flush()
}

fn register_sse_client(
    guard: &mut HubState,
    device_id: String,
    pane_id: Option<String>,
    tx: SyncSender<Vec<u8>>,
    writer: JoinHandle<()>,
) -> u64 {
    if guard.clients.len() >= MAX_SSE_CLIENTS {
        guard.clients.remove(0);
    }
    guard.next_id += 1;
    let id = guard.next_id;
    guard.clients.push(SseClient { _id: id, device_id, pane_id, tx: Some(tx), writer: Some(writer) });
    id
}

impl SseHub {
    pub fn new() -> Self {
        Self::default()
    }

    #[cfg(test)]
    pub fn add_client(
        &self,
        stream: TcpStream,
        device_id: String,
        pane_id: Option<String>,
        initial_snapshot: Option<&str>,
    ) -> io::Result<u64> {
        self.add_client_with_replay(stream, device_id, pane_id, None, initial_snapshot)
    }

    fn snapshot_initial_frames(
        &self,
        pane_id: Option<&str>,
        last_event_id: Option<u64>,
        initial_snapshot: Option<&str>,
    ) -> Vec<String> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        prepare_initial_frames(&guard, pane_id, last_event_id, initial_snapshot)
    }

    pub fn add_client_with_replay(
        &self,
        mut stream: TcpStream,
        device_id: String,
        pane_id: Option<String>,
        last_event_id: Option<u64>,
        initial_snapshot: Option<&str>,
    ) -> io::Result<u64> {
        let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
        let initial_frames = self.snapshot_initial_frames(pane_id.as_deref(), last_event_id, initial_snapshot);
        write_handshake_and_frames(&mut stream, &initial_frames)?;
        let (tx, writer) = spawn_sse_writer(stream)?;
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        Ok(register_sse_client(&mut guard, device_id, pane_id, tx, writer))
    }

    pub fn broadcast_all(&self, event: &str, data: &str) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let id = push_replay_event(&mut guard, event, data, None);
        let frame = format_sse_frame_with_id(id, event, data);
        guard.clients.retain(|c| c.try_push(frame.as_bytes()));
    }

    pub fn broadcast_pane_tail(&self, pane_id: &str, data: &str) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let id = push_replay_event(&mut guard, "pane_tail", data, Some(pane_id));
        let frame = format_sse_frame_with_id(id, "pane_tail", data);
        guard.clients.retain(|c| c.pane_id.as_deref() != Some(pane_id) || c.try_push(frame.as_bytes()));
    }

    pub fn watched_pane_ids(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for c in &self.inner.lock().unwrap_or_else(|e| e.into_inner()).clients {
            if let Some(pid) = c.pane_id.as_ref().filter(|&p| !out.contains(p)) {
                out.push(pid.clone());
            }
        }
        out
    }

    pub fn send_heartbeat(&self) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.clients.retain(|c| c.try_push(b": keepalive\n\n"));
    }

    pub fn disconnect_device(&self, device_id: &str) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.clients.retain(|c| c.device_id != device_id);
    }

    pub fn client_count(&self) -> usize {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).clients.len()
    }

    pub fn close_all(&self) {
        let clients = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            std::mem::take(&mut guard.clients)
        };
        for c in clients {
            c.close_and_join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::net::TcpListener;
    use std::time::Duration;

    fn tcp_pair() -> (TcpStream, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let client = TcpStream::connect(addr).unwrap();
        let (server, _) = listener.accept().unwrap();
        client.set_read_timeout(Some(Duration::from_millis(250))).unwrap();
        (server, client)
    }

    #[test]
    fn sse_hub_streams_initial_snapshot_and_broadcasts_events() {
        let hub = SseHub::default();
        let (server, mut client) = tcp_pair();
        let id = hub.add_client(server, "dev-1".into(), None, Some("{\"panes\":[]}")).unwrap();
        assert!(id > 0);
        assert_eq!(hub.client_count(), 1);
        hub.broadcast_all("status", "{\"panes\":[1]}");
        hub.close_all();

        let mut buf = String::new();
        let _ = client.read_to_string(&mut buf);
        assert!(buf.contains("200 OK"));
        assert!(buf.contains("event: snapshot\ndata: {\"panes\":[]}"));
        assert!(buf.contains("id: 1\nevent: status\ndata: {\"panes\":[1]}"));
    }

    #[test]
    fn sse_hub_replays_missed_events_and_falls_back_on_overflow() {
        let hub = SseHub::default();
        for seq in 1..=5 {
            hub.broadcast_all("status", &format!("{{\"seq\":{seq}}}"));
        }
        let (server, mut client) = tcp_pair();
        hub.add_client_with_replay(server, "dev-r".into(), None, Some(2), Some("{\"snap\":1}")).unwrap();
        hub.close_all();
        let mut replayed = String::new();
        let _ = client.read_to_string(&mut replayed);
        assert!(!replayed.contains("id: 2\n"));
        assert!(replayed.contains("id: 3\nevent: status\ndata: {\"seq\":3}"));
        assert!(replayed.contains("id: 5\nevent: status\ndata: {\"seq\":5}"));
        assert!(!replayed.contains("event: snapshot"));

        for seq in 6..=(MAX_REPLAY_EVENTS as u64 + 12) {
            hub.broadcast_all("status", &format!("{{\"seq\":{seq}}}"));
        }
        let (s2, mut c2) = tcp_pair();
        hub.add_client_with_replay(s2, "dev-r".into(), None, Some(2), Some("{\"snap\":2}")).unwrap();
        hub.close_all();
        let mut fallback = String::new();
        let _ = c2.read_to_string(&mut fallback);
        assert!(fallback.contains("event: snapshot\ndata: {\"snap\":2}"));
    }
}
