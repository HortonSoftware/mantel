//! Over real pipes, each with a name of its own.

use mantel_protocol::line::MAX_LINE;
use mantel_protocol::message::code;
use mantel_protocol::pipe::*;
use mantel_protocol::*;
use std::io::ErrorKind;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SHORT: Duration = Duration::from_secs(5);

struct Echo;
impl Handler for Echo {
    fn call(&self, conn: &Connection, call: Call, reply: Reply) {
        match call.command.as_str() {
            "echo" => reply.finish(Outcome::ok(call.input)),
            // Asks back over the same pipe before it answers.
            "ask back" => {
                conn.call_then(Call::new("you", "echo", call.input), {
                    let mut reply = Some(reply);
                    move |u| {
                        if let (Update::Done(o), Some(r)) = (u, reply.take()) {
                            r.finish(o)
                        }
                    }
                });
            }
            "leave" => {
                let conn = conn.clone();
                std::thread::spawn(move || {
                    conn.close();
                    drop(reply);
                });
            }
            _ => panic!("on purpose"),
        }
    }
}

fn core() -> Hello {
    Hello::new("Core", "0.1.0", Role::Core)
}
fn bar() -> Hello {
    Hello::new("Bar", "0.6.0", Role::Bar)
}
fn serve(name: &PipeName) -> Server {
    let admit = |hello: &Hello, process: u32| {
        assert_eq!(process, std::process::id());
        if hello.role == Role::Bar {
            Ok(Arc::new(Echo) as Arc<dyn Handler>)
        } else {
            Err(Refused::new(code::NOT_WANTED, "Only the bar."))
        }
    };
    Server::start(Listener::bind(name).unwrap(), core(), Arc::new(admit)).unwrap()
}
fn call(name: &PipeName, hello: &Hello) -> Result<Connection, OpenError> {
    Connection::open(connect(name, SHORT).unwrap().ends().unwrap(), hello, Arc::new(Echo), SHORT)
}

#[test]
fn pipe_round_trip_with_many_calls_at_once() {
    let name = PipeName::for_test("round");
    let _server = serve(&name);
    let conn = call(&name, &bar()).unwrap();
    assert_eq!(conn.peer(), &core());
    let calls: Vec<_> = (0..200).map(|i| conn.call(Call::new("x", if i % 2 == 0 { "echo" } else { "ask back" }, json!({ "n": i })))).collect();
    for (i, c) in calls.iter().enumerate().rev() {
        assert_eq!(c.wait_for(SHORT), Some(Outcome::ok(json!({ "n": i }))));
    }
    conn.close();
    assert_eq!(conn.ended(), Some(Ended::Closed));
}

/// Far more than the pipe holds, both ways at the same time.
#[test]
fn pipe_takes_large_lines_both_ways() {
    let name = PipeName::for_test("large");
    let _server = serve(&name);
    let conn = call(&name, &bar()).unwrap();
    let big = json!("x".repeat(MAX_LINE - 200));
    let calls: Vec<_> = (0..8).map(|_| conn.call(Call::new("x", "echo", big.clone()))).collect();
    assert!(calls.iter().all(|c| c.wait_for(SHORT) == Some(Outcome::ok(big.clone()))));
    let Outcome::Failed { code, .. } = conn.call(Call::new("x", "echo", json!("x".repeat(MAX_LINE)))).wait() else { panic!() };
    assert_eq!(code, code::TOO_LONG);
    conn.close();
}

#[test]
fn pipe_brings_the_reason_of_a_refusal() {
    let name = PipeName::for_test("refused");
    let _server = serve(&name);
    let Err(OpenError::Refused(r)) = call(&name, &Hello::new("Else", "1", Role::Tool)) else { panic!() };
    assert_eq!(r.message, "Only the bar.");
    // And the next one is welcome.
    call(&name, &bar()).unwrap().close();
}

#[test]
fn pipe_that_ends_leaves_no_call_open() {
    let name = PipeName::for_test("ends");
    let _server = serve(&name);
    for (command, input) in [("leave", json!(null)), ("panic", json!(null))] {
        let conn = call(&name, &bar()).unwrap();
        let outcome = conn.call(Call::new("x", command, input)).wait_for(SHORT);
        assert!(matches!(outcome, Some(Outcome::Uncertain { .. })), "{command}: {outcome:?}");
    }
    call(&name, &bar()).unwrap().close();
}

#[test]
fn pipe_that_nobody_has_is_told_at_once() {
    let start = Instant::now();
    assert_eq!(connect(&PipeName::for_test("nobody"), SHORT).err().unwrap().kind(), ErrorKind::NotFound);
    assert!(start.elapsed() < Duration::from_secs(1));
}

#[test]
fn pipe_has_one_listener_at_a_time() {
    let name = PipeName::for_test("one");
    let first = Listener::bind(&name).unwrap();
    assert_eq!(Listener::bind(&name).err().unwrap().kind(), ErrorKind::AddrInUse);
    drop(first);
    Listener::bind(&name).unwrap();
}

#[test]
fn pipe_names_stay_on_this_computer() {
    assert!(PipeName::named(r"\\.\pipe\mantel-x").is_ok());
    for bad in [r"\\server\pipe\mantel", r"\\.\pipe\", r"\\.\pipe\a\b", "mantel"] {
        assert!(PipeName::named(bad).is_err(), "{bad}");
    }
}

/// Core comes, goes and comes again; whoever waits is there each time.
#[test]
fn pipe_waits_for_core_to_come() {
    let name = PipeName::for_test("wait");
    let stop = Stopper::new().unwrap();
    let (tx, rx) = channel();
    let waiter = {
        let (name, stop) = (name.clone(), stop.clone());
        std::thread::spawn(move || {
            struct Told(Mutex<Sender<()>>);
            impl Handler for Told {
                fn ended(&self, _: &Connection, _: Ended) {
                    let _ = self.0.lock().unwrap().send(());
                }
            }
            while let Ok(stream) = connect_when_up(&name, &stop) {
                let (over, ended) = channel();
                if let Ok(conn) = Connection::open(stream.ends().unwrap(), &bar(), Arc::new(Told(Mutex::new(over))), SHORT) {
                    let _ = tx.send(conn);
                    let _ = ended.recv();
                }
            }
        })
    };
    for _ in 0..3 {
        assert!(rx.recv_timeout(Duration::from_millis(100)).is_err(), "there is nobody yet");
        let server = serve(&name);
        let conn = rx.recv_timeout(SHORT).unwrap();
        drop(server);
        let _ = conn.call(Call::new("x", "leave", json!(null))).wait_for(SHORT);
    }
    stop.stop();
    waiter.join().unwrap();
}
