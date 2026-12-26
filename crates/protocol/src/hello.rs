//! Which versions can talk to each other.

use crate::line::{LineError, MAX_LINE};
use crate::message::{code, Hello, Message, Protocol, Refused};
use serde_json::Value;

/// The minor version both sides know, or why they cannot talk.
pub fn negotiate(ours: Protocol, our_name: &str, theirs: Protocol, their_name: &str) -> Result<u32, Refused> {
    if ours.major == theirs.major {
        return Ok(ours.minor.min(theirs.minor));
    }
    let older = if theirs.major < ours.major { their_name } else { our_name };
    Err(Refused::new(code::VERSION, format!("{our_name} speaks protocol {ours} and {their_name} speaks {theirs}. Update {older}.")))
}

/// Reads the first line of the other side. The version comes before anything else: a hello of another major version may look different.
pub fn read(line: Result<Option<Vec<u8>>, LineError>, ours: &Hello) -> Result<(Hello, u32), Refused> {
    let bad = |why: &str| Refused::new(code::BAD_HELLO, why);
    let line = match line {
        Ok(Some(line)) => line,
        Ok(None) => return Err(bad("The other side left without a hello.")),
        Err(LineError::TooLong) => return Err(bad(&format!("The first line is longer than {MAX_LINE} bytes."))),
        Err(LineError::Io(e)) => return Err(bad(&format!("The hello could not be read: {e}."))),
    };
    let value: Value = serde_json::from_slice(&line).map_err(|_| bad("The first line is not JSON."))?;
    let kind = value.get("kind").and_then(Value::as_str);
    if kind == Some("refused") {
        return Err(serde_json::from_value(value).unwrap_or_else(|_| bad("The other side refused without a readable reason.")));
    }
    if kind != Some("hello") {
        return Err(bad("The first line has to be a hello."));
    }
    let theirs = value.get("protocol").and_then(|p| serde_json::from_value::<Protocol>(p.clone()).ok()).ok_or_else(|| bad("The hello does not say which protocol it speaks."))?;
    let name = value.get("name").and_then(Value::as_str).unwrap_or("the other program");
    let minor = negotiate(ours.protocol, &ours.name, theirs, name)?;
    match Message::decode(&line) {
        Ok(Message::Hello(hello)) => Ok((hello, minor)),
        Ok(_) => Err(bad("The first line has to be a hello.")),
        Err(b) => Err(bad(&b.report.message)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message::Role;

    fn ours() -> Hello {
        Hello { protocol: Protocol { major: 1, minor: 3 }, name: "Core".into(), version: "0.1.0".into(), role: Role::Core }
    }
    fn first(text: &str) -> Result<(Hello, u32), Refused> {
        read(Ok(Some(text.into())), &ours())
    }

    #[test]
    fn negotiation_takes_the_lower_minor() {
        for (theirs, agreed) in [(0, 0), (3, 3), (9, 3)] {
            let (hello, minor) = first(&format!(r#"{{"kind":"hello","protocol":{{"major":1,"minor":{theirs}}},"name":"Bar","version":"1","role":"bar","later":true}}"#)).unwrap();
            assert_eq!((hello.role, minor), (Role::Bar, agreed));
        }
    }

    #[test]
    fn negotiation_refuses_another_major_and_names_the_older() {
        // Only the version has to be where it always was.
        let r = first(r#"{"kind":"hello","protocol":{"major":2,"minor":0},"who":"?"}"#).unwrap_err();
        assert_eq!(r.code, code::VERSION);
        assert_eq!(r.message, "Core speaks protocol 1.3 and the other program speaks 2.0. Update Core.");
        let r = first(r#"{"kind":"hello","protocol":{"major":0,"minor":7},"name":"Capture"}"#).unwrap_err();
        assert!(r.message.ends_with("Update Capture."), "{}", r.message);
    }

    #[test]
    fn negotiation_wants_a_hello_first() {
        for text in ["{", "[]", "{}", r#"{"kind":"cancel","id":1}"#, r#"{"kind":"hello"}"#, r#"{"kind":"hello","protocol":{"major":1,"minor":0},"name":"x","version":"1","role":"king"}"#] {
            assert_eq!(first(text).unwrap_err().code, code::BAD_HELLO, "{text}");
        }
        assert_eq!(read(Ok(None), &ours()).unwrap_err().code, code::BAD_HELLO);
        assert_eq!(read(Err(LineError::TooLong), &ours()).unwrap_err().code, code::BAD_HELLO);
    }
}
