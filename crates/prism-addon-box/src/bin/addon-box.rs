//! The box alone, for the tests.

use std::net::TcpStream;
use std::process::Command;

use prism_addon_box::{child, lock};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        // Tries to get out; the arguments are a file to write and an address to connect to.
        Some("--try-out") => {
            let locked = args.get(3).is_some() || lock::lock();
            println!("locked {locked}");
            println!("read {}", std::fs::read("/etc/hosts").is_ok());
            println!("list {}", std::fs::read_dir("/").is_ok());
            println!("write {}", std::fs::write(&args[1], "x").is_ok());
            println!("connect {}", TcpStream::connect(&args[2]).is_ok());
            println!("start {}", Command::new("/bin/ls").output().is_ok());
        }
        // As if the system had refused the lock.
        Some("--no-lock") => child::run(false),
        _ => child::main(),
    }
}
