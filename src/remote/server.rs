//! Multi-threaded zero-crate TCP/HTTP/SSE server bridged safely to the GTK main loop.

use std::collections::VecDeque;
use std::ffi::{c_int, c_ulong};
use std::io;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::os::fd::AsRawFd;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: i16,
    revents: i16,
}

const POLLIN: i16 = 0x0001;
const ACCEPT_POLL_MS: c_int = 50;

extern "C" {
    fn poll(fds: *mut PollFd, nfds: c_ulong, timeout: c_int) -> c_int;
}

use crate::remote::auth::{local_hostname, preferred_qr_host, PairedDevice, RemoteAuthStore, TokenScope, PAIRING_TTL_SECS};
use crate::remote::http::{
    bridge_response_to_http, extract_token, origin_matches_host, read_http_request_with_guard,
    route_with_auth, try_public_route, AuthRouteStep, HttpRequest, HttpResponse,
    RemoteBridgeRequest, RemoteBridgeResponse, RouteOutcome,
};
use crate::remote_api_v2::{execute_artifact_off_thread, execute_upload_off_thread, V2BridgeRequest};
use crate::remote::protocol::{build_qr_pair_url, encode_status_json};
use crate::remote::sse::SseHub;

const MAX_HTTP_WORKERS: usize = 24;
const HTTP_IO_TIMEOUT: Duration = Duration::from_secs(5);
const BRIDGE_WAIT_TIMEOUT: Duration = Duration::from_secs(5);

type ReplySlot = Arc<(Mutex<Option<RemoteBridgeResponse>>, Condvar)>;
pub type BridgeQueue = Arc<Mutex<VecDeque<PendingRemoteRequest>>>;
pub type WakeFn = Arc<dyn Fn() + Send + Sync>;

pub struct PendingRemoteRequest {
    pub request: RemoteBridgeRequest,
    reply: ReplySlot,
}

impl PendingRemoteRequest {
    pub fn respond(self, response: RemoteBridgeResponse) {
        let (lock, cvar) = &*self.reply;
        if let Ok(mut slot) = lock.lock() {
            *slot = Some(response);
            cvar.notify_one();
        }
    }

    pub fn respond_with(self, f: impl FnOnce(RemoteBridgeRequest) -> RemoteBridgeResponse) {
        let Self { request, reply } = self;
        let response = f(request);
        let (lock, cvar) = &*reply;
        if let Ok(mut slot) = lock.lock() {
            *slot = Some(response);
            cvar.notify_one();
        };
    }
}

pub struct RemoteServer {
    bind_ip: String,
    port: u16,
    host_name: String,
    auth: Arc<Mutex<RemoteAuthStore>>,
    sse: Arc<SseHub>,
    queue: BridgeQueue,
    shutdown: Arc<AtomicBool>,
    accept_thread: Option<JoinHandle<()>>,
}

fn parse_bind_addr(bind_ip: &str, port: u16) -> io::Result<SocketAddr> {
    format!("{bind_ip}:{port}")
        .parse()
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, format!("invalid bind address: {e}")))
}

impl RemoteServer {
    pub fn start(bind_ip: String, port: u16, devices_path: PathBuf, on_wake: Option<WakeFn>) -> io::Result<Self> {
        let listener = TcpListener::bind(parse_bind_addr(&bind_ip, port)?)?;
        listener.set_nonblocking(true)?;
        let actual_port = listener.local_addr()?.port();
        let host_name = local_hostname();
        let auth = Arc::new(Mutex::new(RemoteAuthStore::load(devices_path)));
        let sse = Arc::new(SseHub::new());
        let queue: BridgeQueue = Arc::new(Mutex::new(VecDeque::new()));
        let shutdown = Arc::new(AtomicBool::new(false));
        let ctx = Arc::new(WorkerCtx {
            host_name: host_name.clone(), auth: Arc::clone(&auth), sse: Arc::clone(&sse),
            queue: Arc::clone(&queue), shutdown: Arc::clone(&shutdown), on_wake,
        });
        let handle = spawn_accept_loop(listener, ctx, Arc::clone(&shutdown))?;
        Ok(Self { bind_ip, port: actual_port, host_name, auth, sse, queue, shutdown, accept_thread: Some(handle) })
    }

    pub fn bind_ip(&self) -> &str {
        &self.bind_ip
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn host_name(&self) -> &str {
        &self.host_name
    }

    pub fn sse(&self) -> &Arc<SseHub> {
        &self.sse
    }

    pub fn drain_pending(&self) -> Vec<PendingRemoteRequest> {
        self.queue.lock().map_or_else(|_| Vec::new(), |mut q| q.drain(..).collect())
    }

    pub fn ensure_pairing_url(&self) -> io::Result<(String, u64)> {
        let now = Instant::now();
        let mut guard = self.auth.lock().unwrap_or_else(|e| e.into_inner());
        let (code, ttl) = match guard.active_pairing_code(now) {
            Some((existing, rem)) => (existing.to_owned(), rem),
            None => (guard.start_pairing(now)?, PAIRING_TTL_SECS),
        };
        let host = preferred_qr_host(&self.bind_ip);
        Ok((build_qr_pair_url(&host, self.port, &code, &self.host_name), ttl))
    }

    pub fn rotate_pairing_url(&self) -> io::Result<(String, u64)> {
        let mut guard = self.auth.lock().unwrap_or_else(|e| e.into_inner());
        let code = guard.start_pairing(Instant::now())?;
        let host = preferred_qr_host(&self.bind_ip);
        Ok((build_qr_pair_url(&host, self.port, &code, &self.host_name), PAIRING_TTL_SECS))
    }

    pub fn list_devices(&self) -> Vec<PairedDevice> {
        self.auth.lock().map_or_else(|_| Vec::new(), |g| g.devices().to_vec())
    }

    pub fn revoke_device(&self, device_id: &str) -> bool {
        let removed = self.auth.lock().map_or(false, |mut g| g.revoke_device(device_id));
        if removed {
            self.sse.disconnect_device(device_id);
        }
        removed
    }

    pub fn connected_clients(&self) -> usize {
        self.sse.client_count()
    }
}

fn fail_pending_requests(queue: &BridgeQueue) {
    let pending: Vec<PendingRemoteRequest> =
        queue.lock().map_or_else(|_| Vec::new(), |mut q| q.drain(..).collect());
    for item in pending {
        item.respond(RemoteBridgeResponse::Error("server shutting down".into()));
    }
}

impl Drop for RemoteServer {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        self.sse.close_all();
        fail_pending_requests(&self.queue);
        if let Some(handle) = self.accept_thread.take() {
            let _ = handle.join();
        }
        fail_pending_requests(&self.queue);
    }
}

struct WorkerCtx {
    host_name: String,
    auth: Arc<Mutex<RemoteAuthStore>>,
    sse: Arc<SseHub>,
    queue: BridgeQueue,
    shutdown: Arc<AtomicBool>,
    on_wake: Option<WakeFn>,
}

fn spawn_accept_loop(
    listener: TcpListener,
    ctx: Arc<WorkerCtx>,
    shutdown: Arc<AtomicBool>,
) -> io::Result<JoinHandle<()>> {
    let active = Arc::new(AtomicUsize::new(0));
    thread::Builder::new()
        .name("akhterm-remote-http".into())
        .spawn(move || accept_loop(listener, ctx, shutdown, active))
}

fn drain_accepted(
    listener: &TcpListener,
    ctx: &Arc<WorkerCtx>,
    shutdown: &Arc<AtomicBool>,
    active: &Arc<AtomicUsize>,
) {
    while !shutdown.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((stream, _)) => {
                let _ = stream.set_nonblocking(false);
                spawn_http_worker(stream, ctx, active);
            }
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => break,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => {
                thread::sleep(Duration::from_millis(25));
                break;
            }
        }
    }
}

fn accept_loop(listener: TcpListener, ctx: Arc<WorkerCtx>, shutdown: Arc<AtomicBool>, active: Arc<AtomicUsize>) {
    let fd = listener.as_raw_fd();
    while !shutdown.load(Ordering::Acquire) {
        let mut pfd = PollFd { fd, events: POLLIN, revents: 0 };
        let ready = unsafe { poll(&mut pfd, 1, ACCEPT_POLL_MS) };
        if shutdown.load(Ordering::Acquire) {
            break;
        }
        if ready <= 0 {
            continue;
        }
        drain_accepted(&listener, &ctx, &shutdown, &active);
    }
}

fn reject_busy(mut stream: TcpStream) {
    let _ = HttpResponse::error(503, "Service Unavailable", "server busy").write_to(&mut stream);
}

fn spawn_http_worker(stream: TcpStream, ctx: &Arc<WorkerCtx>, active: &Arc<AtomicUsize>) {
    if active.fetch_add(1, Ordering::AcqRel) >= MAX_HTTP_WORKERS {
        active.fetch_sub(1, Ordering::AcqRel);
        reject_busy(stream);
        return;
    }
    let ctx = Arc::clone(ctx);
    let active = Arc::clone(active);
    let _ = thread::Builder::new().name("akhterm-remote-req".into()).spawn(move || {
        handle_tcp_client(stream, &ctx);
        active.fetch_sub(1, Ordering::AcqRel);
    });
}

fn execute_bridge_request(breq: RemoteBridgeRequest, ctx: &WorkerCtx) -> RemoteBridgeResponse {
    match breq {
        RemoteBridgeRequest::V2(V2BridgeRequest::PaneUpload { pane_id, filename, data, insert, enter, prompt }) => {
            execute_upload_off_thread(pane_id, filename, data, insert, enter, prompt, |r| enqueue_and_wait(r, ctx))
        }
        RemoteBridgeRequest::V2(V2BridgeRequest::PaneArtifact { pane_id, artifact_id }) => {
            execute_artifact_off_thread(pane_id, artifact_id, |r| enqueue_and_wait(r, ctx))
        }
        other => enqueue_and_wait(other, ctx),
    }
}

fn route_auth_locked(req: &HttpRequest, ctx: &WorkerCtx) -> AuthRouteStep {
    let mut auth = ctx.auth.lock().unwrap_or_else(|e| e.into_inner());
    route_with_auth(req, &mut auth, &ctx.host_name, env!("CARGO_PKG_VERSION"), |dev_id| {
        ctx.sse.disconnect_device(dev_id);
    })
}

fn dispatch_client_http(req: &HttpRequest, ctx: &WorkerCtx) -> RouteOutcome {
    if let Some(resp) = try_public_route(req, env!("CARGO_PKG_VERSION")) {
        return RouteOutcome::Response(resp);
    }
    match route_auth_locked(req, ctx) {
        AuthRouteStep::Response(resp) => RouteOutcome::Response(resp),
        AuthRouteStep::SseSubscribe { device_id, pane_id, last_event_id } => {
            RouteOutcome::SseSubscribe { device_id, pane_id, last_event_id }
        }
        AuthRouteStep::Bridge(breq) => RouteOutcome::Response(bridge_response_to_http(execute_bridge_request(breq, ctx))),
    }
}

fn attach_sse_client(
    stream: TcpStream,
    device_id: String,
    pane_id: Option<String>,
    last_event_id: Option<u64>,
    ctx: &WorkerCtx,
) {
    let snap = match enqueue_and_wait(RemoteBridgeRequest::Status, ctx) {
        RemoteBridgeResponse::Status(s) => Some(encode_status_json(&s)),
        _ => None,
    };
    let _ = ctx.sse.add_client_with_replay(stream, device_id, pane_id, last_event_id, snap.as_deref());
}

fn authorize_upload(head: &HttpRequest, ctx: &WorkerCtx) -> Result<(), HttpResponse> {
    if !origin_matches_host(head) {
        return Err(HttpResponse::error(403, "Forbidden", "origin mismatch"));
    }
    let Some(tok) = extract_token(head) else {
        return Err(HttpResponse::error(401, "Unauthorized", "unauthorized"));
    };
    let mut auth = ctx.auth.lock().unwrap_or_else(|e| e.into_inner());
    match auth.verify_token_scoped(&tok) {
        Some((_, scope)) if scope >= TokenScope::Full => Ok(()),
        Some(_) => Err(HttpResponse::error(403, "Forbidden", "insufficient token scope")),
        None => Err(HttpResponse::error(401, "Unauthorized", "unauthorized")),
    }
}

fn handle_tcp_client(mut stream: TcpStream, ctx: &WorkerCtx) {
    let _ = stream.set_read_timeout(Some(HTTP_IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(HTTP_IO_TIMEOUT));
    let req = match read_http_request_with_guard(&stream, |head| authorize_upload(head, ctx)) {
        Ok(r) => r,
        Err(resp) => { let _ = resp.write_to(&mut stream); return; }
    };
    match dispatch_client_http(&req, ctx) {
        RouteOutcome::Response(resp) => {
            if resp.body.len() > 256 * 1024 {
                let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));
            }
            let _ = resp.write_to(&mut stream);
        }
        RouteOutcome::SseSubscribe { device_id, pane_id, last_event_id } => {
            attach_sse_client(stream, device_id, pane_id, last_event_id, ctx);
        }
    }
}

fn push_bridge_request(request: RemoteBridgeRequest, ctx: &WorkerCtx) -> Option<ReplySlot> {
    if ctx.shutdown.load(Ordering::Acquire) {
        return None;
    }
    let reply: ReplySlot = Arc::new((Mutex::new(None), Condvar::new()));
    let mut guard = ctx.queue.lock().ok()?;
    if ctx.shutdown.load(Ordering::Acquire) {
        return None;
    }
    guard.push_back(PendingRemoteRequest { request, reply: Arc::clone(&reply) });
    drop(guard);
    if let Some(wake) = ctx.on_wake.as_ref() {
        wake();
    }
    Some(reply)
}

fn wait_for_reply(reply: &ReplySlot) -> RemoteBridgeResponse {
    let (lock, cvar) = &**reply;
    let Ok(guard) = lock.lock() else { return RemoteBridgeResponse::Error("reply lock poisoned".into()) };
    match cvar.wait_timeout_while(guard, BRIDGE_WAIT_TIMEOUT, |slot| slot.is_none()) {
        Ok((mut slot, _)) => slot.take().unwrap_or_else(|| RemoteBridgeResponse::Error("timed out".into())),
        Err(_) => RemoteBridgeResponse::Error("wait failed".into()),
    }
}

fn enqueue_and_wait(request: RemoteBridgeRequest, ctx: &WorkerCtx) -> RemoteBridgeResponse {
    match push_bridge_request(request, ctx) {
        Some(reply) => wait_for_reply(&reply),
        None => RemoteBridgeResponse::Error("server shutting down".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    fn http_get(port: u16, path: &str) -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.write_all(format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").as_bytes()).unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        out
    }

    #[test]
    fn remote_server_binds_loopback_and_serves_health_and_pwa() {
        let store_path = std::env::temp_dir().join(format!("akhterm-srv-test-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&store_path);
        let srv = RemoteServer::start("127.0.0.1".into(), 0, store_path.clone(), None).unwrap();
        let health = http_get(srv.port(), "/api/v1/health");
        assert!(health.contains("200 OK") && health.contains("\"api_version\":1"));
        assert!(http_get(srv.port(), "/").contains("AkhTerm Remote"));
        drop(srv);
        let _ = std::fs::remove_file(&store_path);
    }

    #[test]
    fn drop_completes_quickly_when_bound_ip_is_unreachable_and_allows_rebind() {
        let store_path = std::env::temp_dir().join(format!("akhterm-srv-rebind-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&store_path);
        let mut srv = RemoteServer::start("127.0.0.1".into(), 0, store_path.clone(), None).unwrap();
        let port = srv.port();
        srv.bind_ip = "203.0.113.1".into();
        let started = Instant::now();
        drop(srv);
        assert!(started.elapsed() < Duration::from_secs(1), "drop took {:?}", started.elapsed());

        let srv2 = RemoteServer::start("127.0.0.2".into(), port, store_path.clone(), None).unwrap();
        assert_eq!(srv2.port(), port);
        drop(srv2);
        let _ = std::fs::remove_file(&store_path);
    }

    fn raw_http(port: u16, raw: &str) -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.write_all(raw.as_bytes()).unwrap();
        let mut resp = String::new();
        let _ = s.read_to_string(&mut resp);
        resp
    }

    fn issue_scoped_token(srv: &RemoteServer, scope: TokenScope) -> String {
        let mut g = srv.auth.lock().unwrap();
        let code = g.start_pairing(Instant::now()).unwrap();
        g.complete_pairing_scoped(&code, "Test", "web", scope, Instant::now()).unwrap().1
    }

    fn wait_for_queued_bridge(srv: &RemoteServer) {
        for _ in 0..40 {
            if !srv.queue.lock().unwrap().is_empty() {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn bridge_wait_does_not_hold_auth_lock() {
        let store_path = std::env::temp_dir().join(format!("akhterm-srv-lock-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&store_path);
        let srv = RemoteServer::start("127.0.0.1".into(), 0, store_path.clone(), None).unwrap();
        let tok = issue_scoped_token(&srv, TokenScope::ReadOnly);
        let port = srv.port();
        let worker = thread::spawn(move || raw_http(port, &format!("GET /api/v1/status HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {tok}\r\n\r\n")));
        wait_for_queued_bridge(&srv);
        assert!(srv.auth.try_lock().is_ok());
        for item in srv.drain_pending() { item.respond(RemoteBridgeResponse::OkJson("{\"ok\":true}".into())); }
        assert!(worker.join().unwrap().contains("200 OK"));
        drop(srv);
        let _ = std::fs::remove_file(&store_path);
    }

    #[test]
    fn readonly_upload_returns_403_not_401() {
        let store_path = std::env::temp_dir().join(format!("akhterm-srv-403-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&store_path);
        let srv = RemoteServer::start("127.0.0.1".into(), 0, store_path.clone(), None).unwrap();
        let tok = issue_scoped_token(&srv, TokenScope::ReadOnly);
        let req = format!("POST /api/v2/panes/1/upload HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {tok}\r\nContent-Length: 3\r\n\r\nPNG");
        assert!(raw_http(srv.port(), &req).contains("403 Forbidden"));
        drop(srv);
        let _ = std::fs::remove_file(&store_path);
    }
}
