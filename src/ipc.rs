//! Loopback control socket: `medal save`, `medal status`, `medal stop` talk to a
//! running `medal run` process over 127.0.0.1 (never exposed to the network).
//! Requests are single lines: `<COMMAND> <token|-> [args...]`.

use crate::config::Config;
use crate::session::{perform_save, Shared};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

pub enum Command {
    Quit,
    Restart,
}

pub fn serve(
    cfg: Arc<Config>,
    shared: Arc<Shared>,
    tx: Sender<Command>,
) -> Result<(), String> {
    let addr = format!("127.0.0.1:{}", cfg.control_port);
    // Bind here (not in the thread) so a second `medal run` fails loudly
    // instead of silently running a duplicate capture pipeline.
    let listener = TcpListener::bind(&addr).map_err(|e| {
        format!(
            "nie moge zajac portu {} ({}). Inne `medal run` juz dziala?",
            addr, e
        )
    })?;
    thread::Builder::new()
        .name(String::from("medal-ipc"))
        .spawn(move || {
            println!(
                "[medal] sterowanie: tcp {} (medal save / status / stop)",
                addr
            );
            for stream in listener.incoming() {
                match stream {
                    Ok(client) => handle(client, &cfg, &shared, &tx),
                    Err(_) => continue,
                }
            }
        })
        .map_err(|e| format!("nie moge uruchomic watku sterowania: {}", e))?;
    Ok(())
}

fn handle(mut stream: TcpStream, cfg: &Config, shared: &Arc<Shared>, tx: &Sender<Command>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let reader_stream = match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    };
    let mut reader = BufReader::new(reader_stream);
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return;
    }
    let fields: Vec<&str> = line.split_whitespace().collect();
    let command = fields.first().copied().unwrap_or("").to_ascii_uppercase();
    let token = fields.get(1).copied().unwrap_or("-");

    let reply = if !cfg.control_token.is_empty() && token != cfg.control_token {
        String::from("ERR nieprawidlowy token sterowania")
    } else {
        match command.as_str() {
            "PING" => String::from("PONG"),
            "STATUS" => shared.stats.report(),
            "STATUSJSON" => shared.stats.report_json(),
            "SAVE" => {
                let seconds = fields
                    .get(2)
                    .and_then(|v| v.parse::<f64>().ok())
                    .unwrap_or(cfg.buffer_seconds);
                let title = if fields.len() > 3 {
                    fields[3..].join(" ")
                } else {
                    String::from("clip")
                };
                match perform_save(shared, seconds, &title) {
                    Ok(result) => {
                        println!(
                            "[medal] KLIP ZAPISANY: {} \"{}\" ({:.1}s, {}) w {} ms",
                            result.path.display(),
                            result.title,
                            result.seconds,
                            crate::fsutil::human_bytes(result.bytes),
                            result.elapsed_ms
                        );
                        for line in &result.messages {
                            println!("[medal] {}", line);
                        }
                        format!(
                            "OK {}|{:.3}|{}|{}|{}",
                            result.path.display(),
                            result.seconds,
                            result.bytes,
                            result.elapsed_ms,
                            result.title.replace('|', "/")
                        )
                    }
                    Err(e) => format!("ERR {}", e),
                }
            }
            "STOP" | "QUIT" => {
                let _ = tx.send(Command::Quit);
                String::from("OK zatrzymuje nagrywanie")
            }
            "RESTART" => {
                let _ = tx.send(Command::Restart);
                String::from("OK restart enkodera")
            }
            other => format!("ERR nieznane polecenie `{}`", other),
        }
    };

    let _ = stream.write_all(reply.as_bytes());
    let _ = stream.write_all(b"\n");
    let _ = stream.flush();
}

pub fn request(port: u16, line: &str) -> Result<String, String> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).map_err(|e| {
        format!(
            "brak polaczenia z `medal run` na porcie 127.0.0.1:{} ({})",
            port, e
        )
    })?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(180)));
    stream
        .write_all(line.as_bytes())
        .and_then(|_| stream.write_all(b"\n"))
        .and_then(|_| stream.flush())
        .map_err(|e| format!("nie mozna wyslac polecenia: {}", e))?;
    let mut reader = BufReader::new(stream);
    let mut out = String::new();
    reader
        .read_line(&mut out)
        .map_err(|e| format!("brak odpowiedzi: {}", e))?;
    Ok(out.trim().to_string())
}
