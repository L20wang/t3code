//! A per-session tools-only stdio launcher. The catalog is supplied by the operator.
#![forbid(unsafe_code)]
use serde_json::{Value, json};
use std::io::{self, BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

struct Backend(Child);

impl Drop for Backend {
    fn drop(&mut self) {
        drop(self.0.stdin.take());
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if matches!(self.0.try_wait(), Ok(Some(_))) {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn send(mut output: impl Write, message: &Value) -> Result<()> {
    serde_json::to_writer(&mut output, message)?;
    output.write_all(b"\n")?;
    output.flush()?;
    Ok(())
}

enum Event {
    Input(String),
    Closed,
    BackendStopped,
}

fn start(command: &mut Command, init: &Value, events: mpsc::SyncSender<Event>) -> Result<Backend> {
    let mut backend = Backend(
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?,
    );
    let output = backend.0.stdout.take().ok_or("no backend stdout")?;
    let input = backend.0.stdin.as_mut().ok_or("no backend stdin")?;
    let (ready, wait) = mpsc::sync_channel(1);
    let id = init["id"].clone();
    let version = init["params"]["protocolVersion"].clone();
    thread::spawn(move || {
        let mut lines = BufReader::new(output).lines();
        for line in lines.by_ref() {
            let Ok(line) = line else { return };
            let Ok(msg) = serde_json::from_str::<Value>(&line) else {
                return;
            };
            if msg.get("id").is_none() {
                continue;
            }
            if msg["id"] != id
                || msg["result"]["protocolVersion"] != version
                || !msg["result"]["capabilities"]["tools"].is_object()
            {
                return;
            }
            if ready.send(()).is_err() {
                return;
            }
            break;
        }
        drop(ready);
        for line in lines.map_while(std::result::Result::ok) {
            if writeln!(io::stdout(), "{line}").is_err() {
                break;
            }
        }
        let _ = events.send(Event::BackendStopped);
    });
    send(&mut *input, init)?;
    wait.recv_timeout(Duration::from_secs(30))?;
    send(
        input,
        &json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
    )?;
    Ok(backend)
}

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let file = args
        .next()
        .ok_or("expected a catalog path followed by the server command")?;
    let catalog: Value = serde_json::from_reader(BufReader::new(std::fs::File::open(file)?))?;
    let tools = catalog["tools"]
        .as_array()
        .ok_or("expected a tools/list result")?;
    if catalog.get("nextCursor").is_some()
        || tools.is_empty()
        || tools
            .iter()
            .any(|t| !t["name"].is_string() || !t["inputSchema"].is_object())
    {
        return Err("expected a complete, non-empty, single-page tool catalog".into());
    }
    let mut command = Command::new(args.next().ok_or("missing server command")?);
    command.args(args);
    let mut init = None;
    let mut backend: Option<Backend> = None;
    let (events, rx) = mpsc::sync_channel(32);
    let reader = events.clone();
    thread::spawn(move || {
        for line in io::stdin()
            .lock()
            .lines()
            .map_while(std::result::Result::ok)
        {
            if reader.send(Event::Input(line)).is_err() {
                return;
            }
        }
        let _ = reader.send(Event::Closed);
    });
    loop {
        let line = match rx.recv()? {
            Event::Closed => break,
            Event::BackendStopped => return Err("backend closed its output".into()),
            Event::Input(line) => line,
        };
        if let Some(child) = &mut backend {
            let input = child.0.stdin.as_mut().ok_or("backend stopped")?;
            writeln!(input, "{line}")?;
            input.flush()?;
            continue;
        }
        let msg: Value = serde_json::from_str(&line)?;
        let Some(id) = msg.get("id") else { continue };
        let result = match msg["method"].as_str() {
            Some("initialize") if init.is_none() => {
                init = Some(msg.clone());
                json!({"protocolVersion":msg["params"]["protocolVersion"],
                    "capabilities":{"tools":{}},
                    "serverInfo":{"name":"lazy-mcp","version":env!("CARGO_PKG_VERSION")}})
            }
            Some("ping") => json!({}),
            Some("tools/list") if init.is_some() => json!({"tools":tools}),
            Some("tools/call")
                if tools.iter().any(|t| t["name"] == msg["params"]["name"]) && init.is_some() =>
            {
                match start(
                    &mut command,
                    init.as_ref().ok_or("not initialized")?,
                    events.clone(),
                ) {
                    Ok(mut child) => {
                        send(child.0.stdin.as_mut().ok_or("backend stopped")?, &msg)?;
                        backend = Some(child);
                        continue;
                    }
                    Err(_) => {
                        send(
                            io::stdout(),
                            &json!({"jsonrpc":"2.0","id":id,"error":{"code":-32603,"message":"Backend startup failed. Check command and protocol version."}}),
                        )?;
                        continue;
                    }
                }
            }
            _ => {
                send(
                    io::stdout(),
                    &json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Unknown method or tool"}}),
                )?;
                continue;
            }
        };
        send(
            io::stdout(),
            &json!({"jsonrpc":"2.0","id":id,"result":result}),
        )?;
    }
    Ok(())
}
