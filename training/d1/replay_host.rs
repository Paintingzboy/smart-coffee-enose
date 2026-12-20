#[path = "../../firmware/src/model.rs"]
mod model;
#[path = "../../firmware/src/replay_d1.rs"]
mod replay_d1;

use std::io::{self, BufRead};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    for line in io::stdin().lock().lines() {
        let line = line?;
        let command = line
            .trim()
            .strip_prefix("D1|")
            .ok_or("expected D1 command")?;
        println!("{}", replay_d1::serial_result(command)?);
    }
    Ok(())
}
