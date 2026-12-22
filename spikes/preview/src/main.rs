//! Shows off-screen wgpu frames in a Tauri window and measures the result.
//!
//! Usage: preview [ipc|protocol|ws] [seconds] [rgba|yuv]   (default ipc 60 yuv)

mod gpu;

use spike_common::now_ns;
use std::net::TcpListener;
use std::sync::{Arc, Condvar, Mutex, atomic::{AtomicU32, Ordering}};
use std::time::Duration;
use tauri::{Manager, State, ipc::Response};

#[derive(Default)]
struct Shared {
    latest: Mutex<(u32, Arc<Vec<u8>>)>,
    ready: Condvar,
    slider: AtomicU32,
}

impl Shared {
    /// Waits for a frame newer than `after`.
    fn next(&self, after: u32) -> Vec<u8> {
        let g = self.latest.lock().unwrap();
        let (g, _) = self.ready.wait_timeout_while(g, Duration::from_secs(1), |l| l.0 <= after).unwrap();
        let frame = g.1.clone();
        drop(g);
        frame.to_vec()
    }
}

struct Opts { route: String, secs: u32, port: u16, yuv: bool }

#[tauri::command]
fn options(o: State<Opts>) -> (String, u32, u16, bool) {
    (o.route.clone(), o.secs, o.port, o.yuv)
}

#[tauri::command]
fn set_slider(s: State<Arc<Shared>>, value: u32) {
    s.slider.store(value, Ordering::Relaxed);
}

#[tauri::command]
async fn next_frame(s: State<'_, Arc<Shared>>, after: u32) -> Result<Response, String> {
    let s = s.inner().clone();
    tauri::async_runtime::spawn_blocking(move || Response::new(s.next(after))).await.map_err(|e| e.to_string())
}

#[tauri::command]
fn report(app: tauri::AppHandle, result: serde_json::Value) {
    println!("{}", serde_json::to_string_pretty(&result).unwrap());
    app.exit(0);
}

/// Sends one frame per message from the page, so a slow page gets fewer frames.
/// Spike only: the real app needs a secret in the URL and an origin check.
fn serve(listener: TcpListener, s: Arc<Shared>) {
    for conn in listener.incoming().flatten() {
        let _ = conn.set_nodelay(true);
        let Ok(mut ws) = tungstenite::accept(conn) else { continue };
        let mut last = 0;
        while let Ok(m) = ws.read() {
            if !m.is_text() {
                continue;
            }
            let frame = s.next(last);
            if let Some(id) = frame.first_chunk::<4>() {
                last = u32::from_le_bytes(*id);
            }
            if ws.send(tungstenite::Message::Binary(frame.into())).is_err() {
                break;
            }
        }
    }
}

fn render_loop(s: Arc<Shared>, yuv: bool) {
    let mut gpu = gpu::Gpu::new(yuv);
    println!("gpu: {}", gpu.name);
    let (start, step) = (now_ns(), 1_000_000_000 / 60);
    let mut due = start;
    for id in 1..=u32::MAX {
        let slider = s.slider.load(Ordering::Relaxed);
        if let Some(frame) = gpu.frame(id, slider, (now_ns() - start) as f32 / 1e9) {
            let mut l = s.latest.lock().unwrap();
            *l = (id, Arc::new(frame));
            s.ready.notify_all();
        }
        due += step;
        let wait = due - now_ns();
        if wait > 0 {
            std::thread::sleep(Duration::from_nanos(wait as u64));
        } else {
            due = now_ns();
        }
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let route = args.next().unwrap_or_else(|| "ipc".into());
    assert!(matches!(route.as_str(), "ipc" | "protocol" | "ws"), "unknown route {route}");
    let secs = args.next().map_or(60, |s| s.parse().expect("seconds"));
    let yuv = args.next().is_none_or(|f| f == "yuv");
    let shared = Arc::new(Shared::default());
    let s = shared.clone();
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("address").port();
    let ws = shared.clone();
    std::thread::spawn(move || serve(listener, ws));
    tauri::Builder::default()
        .manage(shared)
        .manage(Opts { route, secs, port, yuv })
        .register_asynchronous_uri_scheme_protocol("frame", |ctx, req, responder| {
            let s = ctx.app_handle().state::<Arc<Shared>>().inner().clone();
            let after = req.uri().query().and_then(|q| q.strip_prefix("after=")).and_then(|v| v.parse().ok()).unwrap_or(0);
            tauri::async_runtime::spawn_blocking(move || {
                responder.respond(tauri::http::Response::builder()
                    .header("Access-Control-Allow-Origin", "*")
                    .header("Content-Type", "application/octet-stream")
                    .header("Cache-Control", "no-store")
                    .body(s.next(after)).unwrap());
            });
        })
        .invoke_handler(tauri::generate_handler![options, set_slider, next_frame, report])
        .setup(move |_| {
            std::thread::spawn(move || render_loop(s, yuv));
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("run");
}
