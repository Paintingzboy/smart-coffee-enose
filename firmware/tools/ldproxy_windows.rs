//! Invoke the ESP-IDF GCC driver using a GNU response file on Windows.

use std::env;
use std::error::Error;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::{self, Command, ExitCode};
use std::time::{SystemTime, UNIX_EPOCH};

fn gnu_args(text: &str) -> io::Result<Vec<String>> {
    let mut args = Vec::new();
    let mut word = String::new();
    let mut chars = text.chars();
    let mut quote = None;
    let mut started = false;
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => {
                word.push(
                    chars
                        .next()
                        .ok_or_else(|| io::Error::other("incomplete escape"))?,
                );
                started = true;
            }
            '"' | '\'' if quote.is_none() => {
                quote = Some(ch);
                started = true;
            }
            '"' | '\'' if quote == Some(ch) => quote = None,
            ch if ch.is_whitespace() && quote.is_none() => {
                if started {
                    args.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            _ => {
                word.push(ch);
                started = true;
            }
        }
    }
    if quote.is_some() {
        return Err(io::Error::other("unclosed quote in rustc response file"));
    }
    if started {
        args.push(word);
    }
    Ok(args)
}

fn proxy_args() -> Result<Vec<String>, Box<dyn Error>> {
    let args: Vec<_> = env::args().skip(1).collect();
    // rustc can put its whole invocation in an @file. The ESP-IDF @file
    // inside that invocation belongs to GCC and must stay as one argument.
    if let [single] = args.as_slice() {
        if let Some(file) = single.strip_prefix('@') {
            return Ok(gnu_args(&fs::read_to_string(file)?)?);
        }
    }
    Ok(args)
}

struct ResponseFile(PathBuf);

impl Drop for ResponseFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn run() -> Result<ExitCode, Box<dyn Error>> {
    let mut args = proxy_args()?.into_iter();
    let mut gcc = None;
    let mut cwd = None;
    let mut forwarded = Vec::new();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--ldproxy-linker" => gcc = Some(args.next().ok_or("missing GCC path")?),
            "--ldproxy-cwd" => cwd = Some(args.next().ok_or("missing linker working directory")?),
            _ if arg.starts_with("--ldproxy-") => {
                return Err(format!("unsupported ldproxy option: {arg}").into());
            }
            _ => forwarded.push(arg),
        }
    }
    let gcc = gcc.ok_or("missing --ldproxy-linker")?;
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let path = env::temp_dir().join(format!("espresso-link-{}-{nonce}.rsp", process::id()));
    let mut response = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    let response_file = ResponseFile(path);
    for arg in forwarded {
        write!(response, "\"")?;
        for ch in arg.chars() {
            if ch == '\\' || ch == '"' {
                write!(response, "\\")?;
            }
            write!(response, "{ch}")?;
        }
        writeln!(response, "\"")?;
    }
    drop(response);

    let mut linker = Command::new(gcc);
    if let Some(cwd) = cwd {
        linker.current_dir(cwd);
    }
    let status = linker
        .arg(format!("@{}", response_file.0.display()))
        .status()?;
    Ok(if status.success() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn main() -> ExitCode {
    run().unwrap_or_else(|err| {
        eprintln!("ESP-IDF Windows linker: {err}");
        ExitCode::FAILURE
    })
}
