//! One message per line, and no line longer than a megabyte.

use std::io::{self, Read, Write};

/// In bytes, without the end of the line. Anything larger goes as the path of a file.
pub const MAX_LINE: usize = 1024 * 1024;

#[derive(Debug)]
pub enum LineError {
    /// Nothing after it can be read: the rest of the long line is not looked for.
    TooLong,
    Io(io::Error),
}

/// Cuts what arrives into lines. Never keeps more than one line and one read.
pub struct LineReader<R> {
    from: R,
    buf: Vec<u8>,
    /// Up to here there is no end of a line.
    seen: usize,
    long: bool,
}

impl<R: Read> LineReader<R> {
    pub fn new(from: R) -> Self {
        Self { from, buf: Vec::new(), seen: 0, long: false }
    }

    /// The next line that has something on it; nothing at the end. A last line without an end was cut off, and is not handed out.
    pub fn next_line(&mut self) -> Result<Option<Vec<u8>>, LineError> {
        loop {
            if self.long {
                return Err(LineError::TooLong);
            }
            if let Some(n) = self.buf[self.seen..].iter().position(|&b| b == b'\n') {
                let end = self.seen + n;
                let rest = self.buf.split_off(end + 1);
                let mut line = std::mem::replace(&mut self.buf, rest);
                self.seen = 0;
                line.pop();
                if line.len() > MAX_LINE {
                    self.long = true;
                    continue;
                }
                if line.iter().all(u8::is_ascii_whitespace) {
                    continue;
                }
                return Ok(Some(line));
            }
            self.seen = self.buf.len();
            if self.seen > MAX_LINE {
                self.long = true;
                self.buf = Vec::new();
                self.seen = 0;
                continue;
            }
            let mut chunk = [0u8; 8 * 1024];
            match self.from.read(&mut chunk) {
                Ok(0) => return Ok(None),
                Ok(n) => self.buf.extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(LineError::Io(e)),
            }
        }
    }
}

/// Writes the line and its end in one go, so that the other side wakes up once.
pub fn write_line(mut to: impl Write, line: &str) -> io::Result<()> {
    let mut bytes = Vec::with_capacity(line.len() + 1);
    bytes.extend_from_slice(line.as_bytes());
    bytes.push(b'\n');
    to.write_all(&bytes)?;
    to.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Hands out one byte at a time.
    struct Drip<'a>(&'a [u8]);
    impl Read for Drip<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let Some((first, rest)) = self.0.split_first() else { return Ok(0) };
            buf[0] = *first;
            self.0 = rest;
            Ok(1)
        }
    }

    #[test]
    fn framing_cuts_lines_wherever_reads_end() {
        let text = b"one\r\n\n  \ntwo\nthree\ncut off";
        for drip in [true, false] {
            let from: Box<dyn Read> = if drip { Box::new(Drip(text)) } else { Box::new(&text[..]) };
            let mut r = LineReader::new(from);
            let mut got = Vec::new();
            while let Some(l) = r.next_line().unwrap() {
                got.push(String::from_utf8(l).unwrap());
            }
            assert_eq!(got, ["one\r", "two", "three"]);
        }
    }

    #[test]
    fn framing_takes_the_cap_and_not_a_byte_more() {
        let mut fits = vec![b'x'; MAX_LINE];
        fits.push(b'\n');
        assert_eq!(LineReader::new(&fits[..]).next_line().unwrap().unwrap().len(), MAX_LINE);
        let mut long = vec![b'x'; MAX_LINE + 1];
        long.extend_from_slice(b"\nnext\n");
        let mut r = LineReader::new(&long[..]);
        assert!(matches!(r.next_line(), Err(LineError::TooLong)));
        assert!(matches!(r.next_line(), Err(LineError::TooLong)), "and stays so");
    }

    #[test]
    fn framing_does_not_store_an_endless_line() {
        let mut r = LineReader::new(io::repeat(b'x'));
        assert!(matches!(r.next_line(), Err(LineError::TooLong)));
        assert!(r.buf.capacity() == 0);
    }
}
