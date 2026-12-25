//! A small web server that shows the finished site (`dist`) on this computer.
//!
//! A browser refuses to run the game from a file opened with a double-click, so
//! the page has to come from a server. This one only answers this computer, at
//! http://127.0.0.1:8080, and only reads the files of `dist`. It opens the
//! default browser, then runs until its window is closed. It needs nothing but
//! the Rust compiler; `Jouer.bat` builds and starts it.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Component, Path};
use std::thread;

const ADDRESS: &str = "127.0.0.1:8080";

fn main() {
    if !Path::new("dist/index.html").exists() {
        eprintln!("dist/index.html is missing. Build the site first: trunk build");
        std::process::exit(1);
    }
    let listener = match TcpListener::bind(ADDRESS) {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("Port 8080 is not available: {error}");
            std::process::exit(1);
        }
    };
    println!("Solvable Klondike: http://{ADDRESS}\nClose this window to stop.");
    #[cfg(windows)]
    let _ = std::process::Command::new("cmd")
        .args(["/C", "start", "", &format!("http://{ADDRESS}")])
        .spawn();
    for stream in listener.incoming().flatten() {
        thread::spawn(move || {
            let _ = answer(stream);
        });
    }
}

fn answer(mut stream: TcpStream) -> std::io::Result<()> {
    let mut lines = BufReader::new(stream.try_clone()?).lines();
    let request = lines.next().transpose()?.unwrap_or_default();
    // The rest of the request is read and ignored.
    for line in lines {
        if line?.is_empty() {
            break;
        }
    }
    let target = request.split_whitespace().nth(1).unwrap_or("/");
    let name = target.split(['?', '#']).next().unwrap_or("/").trim_start_matches('/');
    let name = Path::new(if name.is_empty() { "index.html" } else { name });
    // Plain names only: nothing outside `dist` can be asked for.
    let inside = name.components().all(|part| matches!(part, Component::Normal(_)));
    let body = if inside { fs::read(Path::new("dist").join(name)).ok() } else { None };
    let (status, body) = match body {
        Some(body) => ("200 OK", body),
        None => ("404 Not Found", b"Not found".to_vec()),
    };
    let kind = match name.extension().and_then(|end| end.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript",
        Some("wasm") => "application/wasm",
        Some("json") => "application/json",
        Some("png") => "image/png",
        _ => "application/octet-stream",
    };
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    stream.write_all(&body)
}
