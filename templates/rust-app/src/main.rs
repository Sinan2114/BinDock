//! BinDock Module template (Rust, no framework).
//! Contract: bind $HOST:$PORT, /health -> 200, log stdout, SIGTERM graceful,
//! data written to $DATA_DIR. See docs/DEVELOPER-GUIDE.md.
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

static SHUTDOWN: AtomicBool = AtomicBool::new(false);
extern "C" fn on_sigterm(_: i32) { SHUTDOWN.store(true, Ordering::SeqCst); }

fn env(key: &str, default: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| default.to_string())
}

fn main() {
    let host = env("HOST", "127.0.0.1");
    let port: u16 = env("PORT", "18080").parse().expect("PORT must be a number");
    let data_dir = env("DATA_DIR", ".");
    let app_name = env("APP_NAME", "my-app");
    let version = env("BINDOCK_VERSION", "dev");
    std::fs::create_dir_all(&data_dir).ok();

    unsafe { libc::signal(libc::SIGTERM, on_sigterm as usize); }
    unsafe { libc::signal(libc::SIGINT, on_sigterm as usize); }

    let listener = TcpListener::bind((host.as_str(), port))
        .unwrap_or_else(|e| panic!("bind {host}:{port}: {e}"));
    listener.set_nonblocking(true).ok();
    println!("[{app_name}] {version} listening on {host}:{port}, data_dir={data_dir}");

    while !SHUTDOWN.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((mut stream, _)) => {
                let (app_name, version) = (app_name.clone(), version.clone());
                std::thread::spawn(move || {
                    let mut buf = [0u8; 4096];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let path = req.split_whitespace().nth(1).unwrap_or("/");
                    // TODO: replace with your real router/logic (axum, tiny_http, ...)
                    let (status, body) = match path {
                        "/health" => ("200 OK",
                            format!("{{\"ok\":true,\"app\":\"{app_name}\",\"version\":\"{version}\"}}")),
                        "/" => ("200 OK", format!("hello from {app_name} {version}\n")),
                        _ => ("404 Not Found", "not found\n".to_string()),
                    };
                    let _ = write!(stream,
                        "HTTP/1.0 {status}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\n\r\n{body}",
                        body.len());
                });
            }
            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => eprintln!("[{app_name}] accept error: {e}"),
        }
    }
    println!("[{app_name}] SIGTERM received, exiting cleanly");
}
