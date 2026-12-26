//! What a conversation runs over: something to read, something to write, and a way to end both.

use crate::lock;
use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::sync::{Arc, Condvar, Mutex};

pub struct Ends {
    pub read: Box<dyn Read + Send>,
    pub write: Box<dyn Write + Send>,
    /// Wakes a read or a write that is waiting on another thread, and ends both. May be called twice.
    pub close: Arc<dyn Fn() + Send + Sync>,
}

impl Ends {
    /// For streams that end by themselves. A thread that reads stays until they do.
    pub fn new(read: impl Read + Send + 'static, write: impl Write + Send + 'static) -> Self {
        Self { read: Box::new(read), write: Box::new(write), close: Arc::new(|| ()) }
    }
}

/// Two ends within one program, for tests. Each way holds `room` bytes; then a write waits for the reader, as with a pipe.
pub fn duplex(room: usize) -> (Ends, Ends) {
    let way = || Arc::new(Way { room: room.max(1), state: Mutex::new((VecDeque::new(), false)), moved: Condvar::new() });
    let (there, back) = (way(), way());
    let end = |from: &Arc<Way>, to: &Arc<Way>| {
        let both = [from.clone(), to.clone()];
        Ends { read: Box::new(Half(from.clone())), write: Box::new(Half(to.clone())), close: Arc::new(move || both.iter().for_each(|w| w.close())) }
    };
    (end(&back, &there), end(&there, &back))
}

struct Way {
    room: usize,
    /// What is on its way, and whether an end is closed.
    state: Mutex<(VecDeque<u8>, bool)>,
    moved: Condvar,
}

impl Way {
    fn close(&self) {
        lock(&self.state).1 = true;
        self.moved.notify_all();
    }
}

struct Half(Arc<Way>);

impl Drop for Half {
    fn drop(&mut self) {
        self.0.close();
    }
}

impl Read for Half {
    /// What was written before the end can still be read.
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut s = lock(&self.0.state);
        while s.0.is_empty() && !s.1 {
            s = self.0.moved.wait(s).unwrap_or_else(|e| e.into_inner());
        }
        let n = s.0.read(buf)?;
        self.0.moved.notify_all();
        Ok(n)
    }
}

impl Write for Half {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut s = lock(&self.0.state);
        while s.0.len() >= self.0.room && !s.1 {
            s = self.0.moved.wait(s).unwrap_or_else(|e| e.into_inner());
        }
        if s.1 {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        let n = buf.len().min(self.0.room - s.0.len());
        s.0.extend(&buf[..n]);
        self.0.moved.notify_all();
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
