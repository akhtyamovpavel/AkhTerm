//! Multi-client Server-Sent Events (SSE) hub for AkhTerm Remote.

use std::collections::VecDeque;
use std::io::{self, Write};
use std::net::TcpStream;
use std::sync::Mutex;
use std::time::Duration;

pub const MAX_SSE_CLIENTS: usize = 16;
pub const MAX_REPLAY_EVENTS: usize = 128;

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
    stream: TcpStream,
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
    if last_event_id + 1 < oldest.id || last_event_id > state.next_event_id {
        return None;
    }
    let frames = state
        .replay_ring
        .iter()
        .filter(|ev| ev.id > last_event_id && ev.pane_id.as_deref() == pane_id)
        .map(|ev| format_sse_frame_with_id(ev.id, &ev.event, &ev.data))
        .collect();
    Some(frames)
}

fn write_initial_or_replay(
    stream: &mut TcpStream,
    state: &HubState,
    pane_id: Option<&str>,
    last_event_id: Option<u64>,
    initial_snapshot: Option<&str>,
) -> io::Result<()> {
    if let Some(last_id) = last_event_id {
        if let Some(frames) = replay_missed_frames(state, last_id, pane_id) {
            for frame in frames {
                stream.write_all(frame.as_bytes())?;
            }
            return stream.flush();
        }
    }
    if let Some(snap) = initial_snapshot {
        let frame = format_sse_frame_with_id(state.next_event_id, "snapshot", snap);
        stream.write_all(frame.as_bytes())?;
        stream.flush()?;
    }
    Ok(())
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

    pub fn add_client_with_replay(
        &self,
        mut stream: TcpStream,
        device_id: String,
        pane_id: Option<String>,
        last_event_id: Option<u64>,
        initial_snapshot: Option<&str>,
    ) -> io::Result<u64> {
        let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
        stream.write_all(sse_handshake_headers().as_bytes())?;
        stream.flush()?;
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        write_initial_or_replay(&mut stream, &guard, pane_id.as_deref(), last_event_id, initial_snapshot)?;
        if guard.clients.len() >= MAX_SSE_CLIENTS {
            guard.clients.remove(0);
        }
        guard.next_id += 1;
        let id = guard.next_id;
        guard.clients.push(SseClient { _id: id, device_id, pane_id, stream });
        Ok(id)
    }

    pub fn broadcast_all(&self, event: &str, data: &str) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let id = push_replay_event(&mut guard, event, data, None);
        let frame = format_sse_frame_with_id(id, event, data);
        guard.clients.retain_mut(|c| {
            c.pane_id.is_some() || c.stream.write_all(frame.as_bytes()).and_then(|()| c.stream.flush()).is_ok()
        });
    }

    pub fn broadcast_pane_tail(&self, pane_id: &str, data: &str) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let id = push_replay_event(&mut guard, "pane_tail", data, Some(pane_id));
        let frame = format_sse_frame_with_id(id, "pane_tail", data);
        guard.clients.retain_mut(|c| {
            c.pane_id.as_deref() != Some(pane_id)
                || c.stream.write_all(frame.as_bytes()).and_then(|()| c.stream.flush()).is_ok()
        });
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
        guard.clients.retain_mut(|c| {
            c.stream.write_all(b": keepalive\n\n").and_then(|()| c.stream.flush()).is_ok()
        });
    }

    pub fn disconnect_device(&self, device_id: &str) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.clients.retain(|c| c.device_id != device_id);
    }

    pub fn client_count(&self) -> usize {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).clients.len()
    }

    pub fn close_all(&self) {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).clients.clear();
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
