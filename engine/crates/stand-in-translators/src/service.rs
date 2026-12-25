//! A service on this computer that speaks the common chat format and does what a test tells it to.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde_json::{Value, json};

/// A request as it arrived.
#[derive(Debug, Clone, PartialEq)]
pub struct Asked {
    pub path: String,
    pub key: Option<String>,
    /// The byte from which on a file is wanted.
    pub from: Option<usize>,
    /// Null when nothing was sent with it.
    pub body: Value,
}

impl Asked {
    pub fn prompt(&self) -> &str {
        self.body["messages"][0]["content"]
            .as_str()
            .unwrap_or_default()
    }
}

pub enum Reaction {
    /// An ordinary answer with this text.
    Says(String),
    /// A status, a header and a body of the test's own.
    Sends(u16, &'static str, String),
    /// A file, from the byte on that was asked for. The connection ends after so many bytes, if a number is given.
    SendsFile(Arc<Vec<u8>>, Option<usize>),
    /// The connection ends without an answer.
    BreaksOff,
    /// Nothing comes for this long, then the connection ends.
    IsSilent(Duration),
}

pub struct StandInService {
    address: String,
    asked: Arc<Mutex<Vec<Asked>>>,
    is_over: Arc<AtomicBool>,
}

impl StandInService {
    pub fn start(
        react: impl Fn(&Asked) -> Reaction + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let service = Self {
            address: listener.local_addr()?.to_string(),
            asked: Arc::default(),
            is_over: Arc::default(),
        };
        let (asked, is_over) = (service.asked.clone(), service.is_over.clone());
        let react = Arc::new(react);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                if is_over.load(Ordering::SeqCst) {
                    return;
                }
                let (asked, react) = (asked.clone(), react.clone());
                std::thread::spawn(move || {
                    let _ = answer(stream, &asked, &*react);
                });
            }
        });
        Ok(service)
    }

    pub fn address(&self) -> String {
        format!("http://{}/v1", self.address)
    }

    /// Everything that was asked so far.
    pub fn asked(&self) -> Vec<Asked> {
        self.asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl Drop for StandInService {
    fn drop(&mut self) {
        self.is_over.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(&self.address);
    }
}

fn answer(
    stream: TcpStream,
    all: &Mutex<Vec<Asked>>,
    react: &dyn Fn(&Asked) -> Reaction,
) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let path = line.split(' ').nth(1).unwrap_or_default().to_string();
    let (mut key, mut from, mut length) = (None, None, 0);
    loop {
        line.clear();
        reader.read_line(&mut line)?;
        let Some((name, value)) = line.trim().split_once(": ") else {
            break;
        };
        match name.to_ascii_lowercase().as_str() {
            "authorization" => key = value.strip_prefix("Bearer ").map(str::to_string),
            "range" => {
                let range = value.strip_prefix("bytes=");
                from = range.and_then(|range| range.trim_end_matches('-').parse().ok());
            }
            "content-length" => length = value.parse().unwrap_or(0),
            _ => {}
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    let asked = Asked {
        path,
        key,
        from,
        body: if body.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&body)?
        },
    };
    all.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(asked.clone());
    let (status, header, body) = match react(&asked) {
        Reaction::Says(text) => (200, "", usual_answer(&text, "stop")),
        Reaction::Sends(status, header, body) => (status, header, body),
        Reaction::SendsFile(content, at_most) => {
            return send_file(&stream, &content, asked.from, at_most);
        }
        Reaction::BreaksOff => return stream.shutdown(Shutdown::Both),
        Reaction::IsSilent(time) => {
            std::thread::sleep(time);
            return stream.shutdown(Shutdown::Both);
        }
    };
    let header = if header.is_empty() {
        String::new()
    } else {
        format!("{header}\r\n")
    };
    write!(
        &stream,
        "HTTP/1.1 {status} Status\r\nContent-Type: application/json\r\n{header}Content-Length: {}\r\nConnection: \
         close\r\n\r\n{body}",
        body.len()
    )?;
    (&stream).flush()
}

fn send_file(
    mut stream: &TcpStream,
    content: &[u8],
    from: Option<usize>,
    at_most: Option<usize>,
) -> std::io::Result<()> {
    let all = content.len();
    let first = from.unwrap_or(0);
    let Some(rest) = content.get(first..).filter(|rest| !rest.is_empty()) else {
        write!(
            stream,
            "HTTP/1.1 416 Status\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        )?;
        return stream.flush();
    };
    let status = match from {
        Some(_) => format!(
            "206 Status\r\nContent-Range: bytes {first}-{}/{all}",
            all - 1
        ),
        None => "200 Status".into(),
    };
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        rest.len()
    )?;
    stream.write_all(&rest[..at_most.unwrap_or(all).min(rest.len())])?;
    stream.flush()
}

/// The body of an answer, with why it ended.
pub fn usual_answer(text: &str, ended: &str) -> String {
    json!({
        "choices": [{"index": 0, "message": {"role": "assistant", "content": text}, "finish_reason": ended}],
        "usage": {"prompt_tokens": 100, "completion_tokens": 50}
    })
    .to_string()
}

/// What a good model says to a prompt with numbered paragraphs: each one in capitals, with its tags as they were.
pub fn in_capitals(prompt: &str) -> String {
    let start = prompt
        .find("<paragraph number=\"1\">")
        .unwrap_or(prompt.len());
    let mut in_a_tag = false;
    prompt[start..]
        .chars()
        .flat_map(|c| {
            in_a_tag = (in_a_tag || c == '<') && c != '>';
            let capital: Vec<char> = if in_a_tag {
                vec![c]
            } else {
                c.to_uppercase().collect()
            };
            capital
        })
        .collect()
}
