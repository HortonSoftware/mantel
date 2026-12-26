//! What the samples cannot show, because it takes a side that behaves badly on purpose.

use mantel_protocol::connection::MAX_WAITING;
use mantel_protocol::ends::duplex;
use mantel_protocol::line::{write_line, LineReader, MAX_LINE};
use mantel_protocol::*;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SHORT: Duration = Duration::from_secs(5);

fn hello() -> Hello {
    Hello::new("Bar", "0.6.0", Role::Bar)
}

/// A side of ours, and the bare other end after both hellos.
fn open(room: usize) -> (Connection, Ends) {
    let (ours, mut theirs) = duplex(room);
    let them = std::thread::spawn(move || {
        let line = Message::Hello(Hello::new("Core", "0.1.0", Role::Core)).encode().unwrap();
        write_line(&mut theirs.write, &line).unwrap();
        // Read byte by byte, so that nothing after the hello is lost.
        let mut b = [0];
        while b != *b"\n" {
            theirs.read.read_exact(&mut b).unwrap();
        }
        theirs
    });
    let conn = Connection::open(ours, &hello(), Arc::new(()), SHORT).unwrap();
    (conn, them.join().unwrap())
}

#[test]
fn call_that_was_never_sent_is_unavailable() {
    let (conn, theirs) = open(16);
    // Nobody reads: the first call is halfway out, the second still waits.
    let half = conn.call(Call::new("x", "a", json!(null)));
    std::thread::sleep(Duration::from_millis(100));
    let waits = conn.call(Call::new("x", "b", json!(null)));
    (theirs.close)();
    assert!(matches!(half.wait_for(SHORT), Some(Outcome::Uncertain { .. })));
    assert!(matches!(waits.wait_for(SHORT), Some(Outcome::Unavailable { .. })));
}

#[test]
fn side_that_never_reads_is_let_go() {
    let (conn, _theirs) = open(16);
    let big = "x".repeat(MAX_LINE - 200);
    let start = Instant::now();
    let calls: Vec<_> = (0..MAX_WAITING / MAX_LINE + 3).map(|_| conn.call(Call::new("x", "a", json!(big)))).collect();
    assert!(start.elapsed() < SHORT, "sending never waits");
    assert!(matches!(conn.ended(), Some(Ended::Broken(_))));
    assert!(calls.iter().all(|c| c.wait_for(SHORT).is_some()));
}

#[test]
fn close_sends_what_is_waiting_first() {
    let (conn, theirs) = open(16);
    let reader = std::thread::spawn(move || {
        let mut lines = LineReader::new(theirs.read);
        std::iter::from_fn(move || lines.next_line().unwrap()).count()
    });
    for id in 0..20 {
        conn.cancel(id);
    }
    conn.close();
    assert_eq!(reader.join().unwrap(), 20);
}

#[test]
fn close_does_not_wait_forever() {
    let (conn, _theirs) = open(16);
    conn.cancel(1);
    let start = Instant::now();
    conn.close();
    assert!(start.elapsed() < SHORT);
}

#[test]
fn hello_that_never_comes_is_given_up() {
    // With little room, not even our own hello gets out.
    for room in [1024, 16] {
        let (ours, _theirs) = duplex(room);
        let r = Connection::open(ours, &hello(), Arc::new(()), Duration::from_millis(50));
        assert!(matches!(r, Err(OpenError::TimedOut)));
    }
}

#[test]
fn reply_that_is_dropped_or_too_long_is_uncertain() {
    struct Bad(Mutex<Vec<String>>);
    impl Handler for Bad {
        fn call(&self, _: &Connection, call: Call, reply: Reply) {
            self.0.lock().unwrap().push(call.command.clone());
            if call.command == "long" {
                reply.finish(Outcome::ok(json!("x".repeat(MAX_LINE))));
            }
        }
    }
    let (a, b) = duplex(1024);
    let bad = Arc::new(Bad(Mutex::default()));
    let handler = bad.clone();
    let server = std::thread::spawn(move || Connection::accept(a, &Hello::new("Core", "0.1.0", Role::Core), SHORT, |_| Ok(handler)).unwrap());
    let conn = Connection::open(b, &hello(), Arc::new(()), SHORT).unwrap();
    for command in ["drop", "long"] {
        let o = conn.call(Call::new("x", command, json!(null))).wait_for(SHORT);
        assert!(matches!(o, Some(Outcome::Uncertain { .. })), "{o:?}");
    }
    assert_eq!(*bad.0.lock().unwrap(), ["drop", "long"]);
    server.join().unwrap().close();
}
