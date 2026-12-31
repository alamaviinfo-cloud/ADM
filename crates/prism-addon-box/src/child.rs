//! The second process, from the inside.

use std::io::{BufRead, BufReader, Read, Write};

use crate::engine::{Limits, Pipe, serve};
use crate::lock::lock;
use crate::proto::{FromBox, MAX_LINE, Stop, ToBox};

/// What ADM starts itself with to become the box.
pub const FLAG: &str = "--addon-box";

/// Becomes the box; ends when ADM is gone.
pub fn main() -> ! {
    run(lock())
}

#[doc(hidden)]
pub fn run(locked: bool) -> ! {
    let from = BufReader::new(std::io::stdin().lock());
    let to = std::io::stdout().lock();
    let mut adm = Lines { from, to };
    // Without its lock the box never sees any code.
    if !locked {
        adm.send(FromBox::Failed { stop: Stop::NoLock });
        std::process::exit(1);
    }
    serve(adm, Limits::default(), locked);
    std::process::exit(0)
}

/// The line to ADM over two streams.
pub(crate) struct Lines<R, W> {
    pub from: R,
    pub to: W,
}

impl<R: BufRead, W: Write> Pipe for Lines<R, W> {
    fn send(&mut self, m: FromBox) {
        // When nobody reads any more, `next` ends as well.
        if let Ok(mut line) = serde_json::to_vec(&m) {
            line.push(b'\n');
            let _ = self.to.write_all(&line).and_then(|()| self.to.flush());
        }
    }

    fn next(&mut self) -> Option<ToBox> {
        let mut line = Vec::new();
        let mut one = (&mut self.from).take(MAX_LINE as u64);
        one.read_until(b'\n', &mut line).ok()?;
        serde_json::from_slice(&line).ok()
    }
}
