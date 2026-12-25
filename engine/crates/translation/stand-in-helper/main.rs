//! A helper process that needs no model, for the tests. It speaks as the real one does and "translates" by writing
//! in capital letters. Its first argument says how it behaves; `dies-once` leaves the file named by the second.

use std::io::{BufRead, Write, stdin, stdout};

use serde_json::{Value, json};

fn say(line: &Value) {
    let mut out = stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

fn main() {
    let mut arguments = std::env::args().skip(1);
    let manner = arguments.next().unwrap_or_default();
    let mark = arguments.next().unwrap_or_default();
    if manner == "no-model" {
        say(&json!({"failed": "no model folder with a config.json"}));
        return;
    }
    say(&json!({"ready": true}));
    for line in stdin().lock().lines() {
        let Ok(line) = line else { return };
        let batch: Value = serde_json::from_str(&line).unwrap_or_default();
        let requests = batch["requests"].as_array().cloned().unwrap_or_default();
        for (number, request) in requests.iter().rev().enumerate() {
            let dies =
                manner == "dies" || manner == "dies-once" && !std::path::Path::new(&mark).exists();
            if dies && number == 1 {
                let _ = std::fs::write(&mark, "");
                eprintln!("[METAL] Command buffer execution failed: Insufficient Memory");
                std::process::exit(134);
            }
            if manner == "breaks-off" && number == 1 {
                return;
            }
            let prompt = request["prompt"].as_str().unwrap_or_default();
            let text = prompt.split_once("\n\n").map_or(prompt, |(_, text)| text);
            if text.contains("too long") {
                say(&json!({"id": request["id"], "error": "it needs 40000 tokens"}));
                continue;
            }
            say(
                &json!({"id": request["id"], "text": text.to_uppercase(), "stopReason": "finished"}),
            );
        }
        if manner == "hangs" {
            std::thread::sleep(std::time::Duration::from_secs(600));
        }
        say(&json!({"done": true}));
    }
}
