//! `wq serve-stdin`: the operations for as long as stdin is open, as the App's window has them, for the frontend's
//! end-to-end tests: background jobs go on from one request to the next. Requests and answers are lines of JSON:
//!
//! - in: `{"id": …, "name": "jobs_start", "body": "{…}"}`, body being the text `POST /api/<name>` would get;
//! - out: `{"id": …, "exit": 0, "body": "{…}"}`, id as it came, body the answer's text and exit what `wq op` would end
//!   with.
//!
//! Every request has a thread of its own, so answers may come in another order. The end of stdin is the window
//! closing: the answers under way are given, then the jobs are stopped.

use std::io::{BufRead, Write};
use std::sync::Mutex;
use std::thread;

use serde_json::{Value, json};
use wq_service::Context;
use wq_service::jobs::Queue;

use crate::op;

/// Answers the lines of input on output until input ends; an error says which line is no request, or what failed.
pub fn serve(input: impl BufRead, output: impl Write + Send, context: Context) -> Result<(), String> {
    let queue = context.settings.as_deref().map(Queue::beside);
    let context = Context {
        jobs: queue.clone(),
        ..context
    };
    let output = Mutex::new(output);
    let read = thread::scope(|requests| {
        for (line, number) in input.lines().zip(1..) {
            let line = line.map_err(|error| format!("cannot read stdin: {error}"))?;
            let (id, name, body) = request(&line).ok_or_else(|| format!("line {number} is no request"))?;
            let (context, output) = (&context, &output);
            requests.spawn(move || {
                let (text, exit) = op::run(&name, body.as_bytes(), context);
                let answer = json!({ "id": id, "exit": exit.code(), "body": text });
                let mut output = output.lock().expect("no answer panicked");
                // a caller that is gone needs no answer
                let _ = writeln!(output, "{answer}").and_then(|()| output.flush());
            });
        }
        Ok(())
    });
    if let Some(queue) = queue {
        queue.stop_all();
    }
    read
}

/// A line's id, operation and body.
fn request(line: &str) -> Option<(Value, String, String)> {
    let mut line: Value = serde_json::from_str(line).ok()?;
    let text = |key: &str| line.get(key)?.as_str().map(str::to_string);
    let (name, body) = (text("name")?, text("body")?);
    Some((line["id"].take(), name, body))
}
