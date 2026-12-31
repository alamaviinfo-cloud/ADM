//! Films cut for streaming (YouTube's, and what many servers keep) may leave their length out of
//! the header: it is only in the index behind it. VLC then neither knows how long the film is
//! nor jumps in it. It gets the length where the header has room for it; the file stays as it is.

use prism_video::index::{self, IndexError};

/// The headers of such films are small. A bigger one belongs to a whole film.
const MAX_HEADER: u64 = 256 * 1024;
const MAX_INDEX: u64 = 4 << 20;

/// What VLC is told instead of the zeros in the file.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Length {
    at: u64,
    bytes: Vec<u8>,
}

impl Length {
    /// Writes it into what was read of the file from `from` on.
    pub fn put_into(&self, from: u64, data: &mut [u8]) {
        for (i, b) in self.bytes.iter().enumerate() {
            let at = (self.at + i as u64).checked_sub(from);
            if let Some(place) = at.and_then(|at| data.get_mut(at as usize)) {
                *place = *b;
            }
        }
    }
}

/// What the beginning of a file says.
#[derive(Debug, PartialEq)]
pub(crate) enum Look {
    /// The first so many bytes are needed to tell.
    Need(u64),
    /// Nothing is missing, or nothing can be done.
    Fine,
    Missing(Length),
}

fn number(b: &[u8]) -> u64 {
    b.iter().fold(0, |n, b| n << 8 | u64::from(*b))
}

/// The box at `at`: its name, where its contents begin, and its end.
fn piece(b: &[u8], at: usize) -> Option<(&[u8], usize, u64)> {
    let head = b.get(at..at + 8)?;
    let size = number(&head[..4]);
    // Longer sizes and "to the end" are for the film's data.
    (size >= 8).then_some((&head[4..], at + 8, at as u64 + size))
}

pub(crate) fn look(head: &[u8]) -> Look {
    if head.len() < 12 {
        return Look::Need(12);
    }
    if &head[4..8] != b"ftyp" {
        return Look::Fine;
    }
    let mut at = 0;
    let (from, end) = loop {
        if head.len() < at + 8 {
            return Look::Need(at as u64 + 8);
        }
        match piece(head, at) {
            Some((b"moov", from, end)) => break (from, end),
            Some((b"mdat" | b"moof", ..)) | None => return Look::Fine,
            Some((.., end)) if end > MAX_HEADER => return Look::Fine,
            Some((.., end)) => at = end as usize,
        }
    };
    if end > MAX_HEADER {
        return Look::Fine;
    }
    if (head.len() as u64) < end {
        return Look::Need(end);
    }
    let header = &head[..end as usize];
    let (mut at, mut place, mut in_pieces) = (from, None, false);
    while let Some((name, from, end)) = piece(header, at) {
        match name {
            b"mvhd" => place = length_in(header, from),
            b"mvex" => in_pieces = true,
            _ => {}
        }
        at = end as usize;
    }
    let Some((at, wide, scale)) = place.filter(|_| in_pieces) else {
        return Look::Fine;
    };
    let secs = match index::parse(head, None) {
        Err(IndexError::NeedMore(n)) if n <= MAX_INDEX && n > head.len() as u64 => {
            return Look::Need(n);
        }
        Ok(ix) => ix.pieces.last().map_or(0.0, |p| p.end),
        Err(_) => 0.0,
    };
    let length = (secs * scale as f64).round() as u64;
    if length == 0 || !wide && length >= u64::from(u32::MAX) {
        return Look::Fine;
    }
    let bytes = length.to_be_bytes();
    Look::Missing(Length {
        at: at as u64,
        bytes: bytes[if wide { 0 } else { 4 }..].to_vec(),
    })
}

/// Where the film's header keeps a length of zero: the place, whether it is eight bytes wide,
/// and how many of its units make a second.
fn length_in(b: &[u8], from: usize) -> Option<(usize, bool, u64)> {
    let wide = *b.get(from)? == 1;
    let (scale, at, end) = match wide {
        true => (from + 20, from + 24, from + 32),
        false => (from + 12, from + 16, from + 20),
    };
    let now = number(b.get(at..end)?);
    let scale = number(b.get(scale..scale + 4)?);
    (now == 0 && scale > 0).then_some((at, wide, scale))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boxed(name: &str, data: &[u8]) -> Vec<u8> {
        let size = (data.len() as u32 + 8).to_be_bytes();
        [&size, name.as_bytes(), data].concat()
    }

    /// `length` in units of 1/1000 s; the index has two pieces of 1.5 s.
    fn film(wide: bool, length: u64, pieces: bool) -> Vec<u8> {
        let mut mvhd = vec![u8::from(wide), 0, 0, 0];
        mvhd.extend(vec![7; if wide { 16 } else { 8 }]);
        mvhd.extend(1000u32.to_be_bytes());
        mvhd.extend(&length.to_be_bytes()[if wide { 0 } else { 4 }..]);
        mvhd.extend([9; 40]);
        let mut moov = boxed("mvhd", &mvhd);
        moov.extend(boxed("trak", &[1; 30]));
        if pieces {
            moov.extend(boxed("mvex", &[2; 12]));
        }
        let mut sidx = vec![0; 8];
        sidx.extend(600u32.to_be_bytes());
        sidx.extend([0; 8]);
        sidx.extend([0, 0, 0, 2]);
        for _ in 0..2 {
            sidx.extend(500u32.to_be_bytes());
            sidx.extend(900u32.to_be_bytes());
            sidx.extend([0; 4]);
        }
        let all = [
            boxed("ftyp", b"isom0000"),
            boxed("moov", &moov),
            boxed("sidx", &sidx),
        ];
        [all.concat(), boxed("moof", &[3; 50])].concat()
    }

    /// Reads as much as is asked for, as the server does.
    fn found(film: &[u8]) -> Look {
        let mut n = 0;
        loop {
            match look(&film[..n]) {
                Look::Need(more) if more as usize > n && more as usize <= film.len() => {
                    n = more as usize;
                }
                said => return said,
            }
        }
    }

    #[test]
    fn a_length_left_out_is_found_in_the_index() {
        for wide in [false, true] {
            let film = film(wide, 0, true);
            let Look::Missing(l) = found(&film) else {
                panic!("wide {wide}")
            };
            let mut whole = film.clone();
            l.put_into(0, &mut whole);
            assert_eq!(whole, self::film(wide, 3000, true));
            // In pieces, wherever they begin.
            for cut in 1..film.len() {
                let (mut a, mut b) = (film[..cut].to_vec(), film[cut..].to_vec());
                l.put_into(0, &mut a);
                l.put_into(cut as u64, &mut b);
                assert_eq!([a, b].concat(), whole, "{cut}");
            }
        }
    }

    #[test]
    fn other_films_are_left_alone() {
        assert_eq!(found(&film(false, 3000, true)), Look::Fine);
        assert_eq!(
            found(&film(true, 0, false)),
            Look::Fine,
            "not cut in pieces"
        );
        let mkv = [0x1A, 0x45, 0xDF, 0xA3, 1, 2, 3, 4, 5, 6, 7, 8, 9];
        assert_eq!(found(&mkv), Look::Fine);
        // Its header is at its end.
        let late = [boxed("ftyp", b"isom0000"), boxed("mdat", &[0; 90])].concat();
        assert_eq!(found(&late), Look::Fine);
        let big = [
            boxed("ftyp", b"isom0000"),
            vec![0, 90, 0, 0],
            b"moov".to_vec(),
        ]
        .concat();
        assert_eq!(found(&big), Look::Fine);
        let broken = [boxed("ftyp", b"isom0000"), vec![0; 40]].concat();
        assert_eq!(found(&broken), Look::Fine);
        assert_eq!(look(b"\0\0\0"), Look::Need(12));
    }
}
