//! Lets tests look inside the page on systems whose web engine has no debugging port. Only built
//! with `--features drive`, and only listens when `MARGIN_DRIVE` gives a port.
//!
//! `POST /<window>` runs the body in that window's page. `POST /<window>/width` resizes it.
//! `GET /` lists the windows.

use crate::app::UserEvent;
use crate::window::View;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{channel, Sender};
use std::time::Duration;
use tao::event_loop::EventLoopProxy;

pub struct Command {
    path: String,
    body: String,
    reply: Sender<String>,
}

impl Command {
    pub fn run(self, views: Vec<(u32, String, &View)>) {
        let mut path = self.path.trim_matches('/').split('/');
        let id = path.next().and_then(|id| id.parse::<u32>().ok());
        let Some((_, _, view)) = views.iter().find(|(v, ..)| Some(*v) == id) else {
            let list: Vec<_> = views.iter().map(|(id, name, view)| serde_json::json!({ "id": id, "title": name, "shown": view.shown })).collect();
            let _ = self.reply.send(serde_json::to_string(&list).unwrap());
            return;
        };
        if path.next() == Some("width") {
            let size = view.window.inner_size().to_logical::<f64>(view.window.scale_factor());
            view.window.set_inner_size(tao::dpi::LogicalSize::new(self.body.parse().unwrap_or(size.width), size.height));
            let _ = self.reply.send("null".into());
        } else {
            view.eval(&self.body, move |result| drop(self.reply.send(result)));
        }
    }
}

pub fn listen(proxy: EventLoopProxy<UserEvent>) {
    let Some(port) = std::env::var("MARGIN_DRIVE").ok().and_then(|p| p.parse::<u16>().ok()) else { return };
    std::thread::spawn(move || {
        let listener = TcpListener::bind(("127.0.0.1", port)).expect("the test port is free");
        for client in listener.incoming().flatten() {
            let proxy = proxy.clone();
            std::thread::spawn(move || serve(client, &proxy));
        }
    });
}

fn serve(client: TcpStream, proxy: &EventLoopProxy<UserEvent>) -> Option<()> {
    let mut reader = BufReader::new(&client);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let path = line.split(' ').nth(1)?.to_string();
    let mut length = 0;
    loop {
        let mut header = String::new();
        reader.read_line(&mut header).ok()?;
        if header.trim().is_empty() {
            break;
        }
        if let Some(value) = header.to_ascii_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse().ok()?;
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    let (reply, answer) = channel();
    let _ = proxy.send_event(UserEvent::Drive(Command { path, body: String::from_utf8(body).ok()?, reply }));
    let answer = answer.recv_timeout(Duration::from_secs(5)).unwrap_or_default();
    write!(&client, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len()).ok()
}
