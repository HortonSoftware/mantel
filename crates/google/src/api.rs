//! One request to an interface of Google, and what became of it.

use crate::http::{Method, NetError, Request, Response, Web};
use crate::keep::Secret;
use crate::lock;
use crate::sign::{self, Access, Client, Places};
use crate::when::{read_http_date, DAY, HOUR, MINUTE};
use serde_json::Value;
use std::sync::Mutex;

/// Why there is no answer. The words of Google are not kept: they could quote something private.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fail {
    /// There was no way to Google. Nothing was done.
    Unreachable,
    /// The answer was lost. A change may have been made.
    Lost,
    /// Google had trouble. A change may have been made.
    Server,
    /// Too much was asked. Nothing was done; not again before so many milliseconds. 0: Google did not say.
    Wait(u64),
    /// The sign-in has expired or was withdrawn.
    SignedOut,
    /// Google does not know the client, or its secret is wrong.
    BadClient,
    /// The person has not allowed this part.
    NotAllowed,
    /// This interface is not switched on in the project.
    NotOn,
    /// 404
    Missing,
    /// 409
    Taken,
    /// 410
    Gone,
    /// 412: it is not what it was any more.
    Changed,
    /// Any other no. Asking again would not help.
    Refused(u16, String),
    /// The answer makes no sense.
    Odd,
}

/// Google puts the reason in several places, by the age of the interface.
fn reason(v: &Value) -> String {
    let e = &v["error"];
    let details = e["details"].as_array().and_then(|d| d.iter().find_map(|d| d["reason"].as_str()));
    // A code is a word. Anything else is not for us.
    let word = |r: &&str| r.len() <= 64 && r.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    [e["errors"][0]["reason"].as_str(), details, e["status"].as_str(), e.as_str()].into_iter().flatten().find(word).unwrap_or("").into()
}

fn wait(r: &Response, now: u64) -> u64 {
    let Some(text) = r.retry_after.as_deref().map(str::trim) else { return 0 };
    let ms = match text.parse::<u64>() {
        Ok(s) => s.saturating_mul(1000),
        // Both by the clock of Google, or ours being wrong would make it wrong.
        Err(_) => read_http_date(text).map_or(0, |t| t.saturating_sub(r.date.as_deref().and_then(read_http_date).unwrap_or(now))),
    };
    ms.min(DAY)
}

/// Sorts an answer. An empty one is a null.
pub fn outcome(answer: Result<Response, NetError>, now: u64) -> Result<Value, Fail> {
    let r = answer.map_err(|e| match e {
        NetError::Unreachable => Fail::Unreachable,
        NetError::Lost => Fail::Lost,
    })?;
    if (200..300).contains(&r.status) {
        return if r.body.is_empty() { Ok(Value::Null) } else { serde_json::from_slice(&r.body).map_err(|_| Fail::Odd) };
    }
    let reason = reason(&serde_json::from_slice(&r.body).unwrap_or(Value::Null));
    Err(match (r.status, reason.as_str()) {
        (400 | 401 | 403, "invalid_grant") => Fail::SignedOut,
        (400 | 401 | 403, "invalid_client" | "unauthorized_client" | "deleted_client") => Fail::BadClient,
        (401, _) => Fail::SignedOut,
        (403, "dailyLimitExceeded" | "quotaExceeded") => Fail::Wait(wait(&r, now).max(HOUR)),
        (403, "rateLimitExceeded" | "userRateLimitExceeded" | "RATE_LIMIT_EXCEEDED") | (429, _) => Fail::Wait(wait(&r, now)),
        (403, "accessNotConfigured" | "SERVICE_DISABLED") => Fail::NotOn,
        (403, "insufficientPermissions" | "ACCESS_TOKEN_SCOPE_INSUFFICIENT") => Fail::NotAllowed,
        (404, _) => Fail::Missing,
        (409, _) => Fail::Taken,
        (410, _) => Fail::Gone,
        (412, _) => Fail::Changed,
        // The proxy between us and Google wants a password.
        (407, _) => Fail::Unreachable,
        (408, _) | (500.., _) => Fail::Server,
        (s, _) => Fail::Refused(s, reason),
    })
}

/// A sign-in in use.
pub struct Auth {
    pub client: Client,
    pub refresh: Mutex<Secret>,
    pub access: Mutex<Option<Access>>,
}

impl Auth {
    pub fn new(client: Client, refresh: Secret, access: Option<Access>) -> Self {
        Self { client, refresh: Mutex::new(refresh), access: Mutex::new(access) }
    }
}

pub struct Api<'a> {
    pub web: &'a dyn Web,
    pub places: &'a Places,
    pub auth: &'a Auth,
    pub now: u64,
}

impl Api<'_> {
    fn token(&self, not: Option<&Secret>) -> Result<Secret, Fail> {
        let mut access = lock(&self.auth.access);
        if let Some(a) = access.as_ref().filter(|a| a.until > self.now + 2 * MINUTE && Some(&a.token) != not) {
            return Ok(a.token.clone());
        }
        let refresh = lock(&self.auth.refresh).clone();
        let (new, next) = sign::renew(self.web, self.places, &self.auth.client, &refresh, self.now).map_err(|e| match e {
            // Whatever was to be asked with it has not been asked.
            Fail::Lost | Fail::Server | Fail::Odd => Fail::Wait(0),
            e => e,
        })?;
        if let Some(n) = next {
            *lock(&self.auth.refresh) = n;
        }
        let token = new.token.clone();
        *access = Some(new);
        Ok(token)
    }

    /// `etag`: only if it is still that version.
    pub fn send(&self, method: Method, url: &str, body: Option<&Value>, etag: Option<&str>) -> Result<Value, Fail> {
        let mut token = self.token(None)?;
        for last in [false, true] {
            let mut headers = vec![("Authorization", format!("Bearer {}", token.show())), ("Accept", "application/json".into())];
            if body.is_some() {
                headers.push(("Content-Type", "application/json".into()));
            }
            // It goes into a header, so it must not end one.
            if let Some(e) = etag.filter(|e| !e.is_empty() && e.bytes().all(|b| b.is_ascii_graphic())) {
                headers.push(("If-Match", e.into()));
            }
            let request = Request { method, url: url.into(), headers, body: body.map(|b| b.to_string().into_bytes()).unwrap_or_default() };
            let answer = self.web.send(&request);
            // The token may have been withdrawn before its time. One new one is worth a try, two would not be.
            if !last && answer.as_ref().is_ok_and(|r| r.status == 401) {
                token = self.token(Some(&token))?;
                continue;
            }
            return outcome(answer, self.now);
        }
        Err(Fail::SignedOut)
    }

    pub fn get(&self, url: &str) -> Result<Value, Fail> {
        self.send(Method::Get, url, None, None)
    }

    /// All pages, one after the other. `url` has a query already. `each` gets every page, the last one as well.
    pub fn pages(&self, url: &str, mut each: impl FnMut(&Value)) -> Result<(), Fail> {
        let mut page = String::new();
        // No list of a person is that long, so by then something goes round in circles.
        for _ in 0..200 {
            let v = self.get(&if page.is_empty() { url.to_string() } else { format!("{url}&pageToken={}", crate::http::escape(&page)) })?;
            each(&v);
            match v["nextPageToken"].as_str().filter(|p| !p.is_empty()) {
                Some(p) if p != page => page = p.into(),
                None => return Ok(()),
                Some(_) => break,
            }
        }
        Err(Fail::Odd)
    }
}

/// How long to leave Google alone after so many failures in a row. `chance` is from 0 to 1, so that not everybody comes back at once.
pub fn pause(fails: u32, chance: f64) -> u64 {
    let most = if fails <= 7 { 64_000 } else { 15 * MINUTE };
    (1000 << fails.clamp(1, 12)).min(most) + (chance * 1000.0) as u64
}

/// Text from somebody else, made fit for one line: no control characters, nothing invisible, and not endless.
pub fn plain(text: &str, most: usize) -> String {
    let mut out = String::new();
    let mut count = 0;
    for word in text.split(|c: char| c.is_whitespace() || c.is_control()) {
        // Marks that turn the direction of writing can make a name look like another one. The others only fill up space.
        let hidden = |c: &char| matches!(*c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}');
        let word: String = word.chars().filter(|c| !hidden(c)).collect();
        if word.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
            count += 1;
        }
        for c in word.chars() {
            if count >= most {
                return out.trim_end().to_string() + "\u{2026}";
            }
            out.push(c);
            count += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn answer(status: u16, body: Value) -> Result<Response, NetError> {
        Ok(Response { status, body: body.to_string().into_bytes(), ..Response::default() })
    }

    #[test]
    fn answers_are_told_apart() {
        let old = |r: &str| json!({ "error": { "code": 403, "message": "words", "errors": [{ "reason": r }], "status": "PERMISSION_DENIED" } });
        let new = |r: &str| json!({ "error": { "code": 403, "status": "PERMISSION_DENIED", "details": [{ "x": 1 }, { "reason": r }] } });
        for (status, body, fail) in [
            (403, old("rateLimitExceeded"), Fail::Wait(0)),
            (403, old("dailyLimitExceeded"), Fail::Wait(HOUR)),
            (403, new("SERVICE_DISABLED"), Fail::NotOn),
            (403, new("ACCESS_TOKEN_SCOPE_INSUFFICIENT"), Fail::NotAllowed),
            (403, old("forbidden"), Fail::Refused(403, "forbidden".into())),
            (400, json!({ "error": "invalid_grant", "error_subtype": "invalid_rapt" }), Fail::SignedOut),
            (401, json!({ "error": "invalid_client" }), Fail::BadClient),
            (400, old("not one word"), Fail::Refused(400, "PERMISSION_DENIED".into())),
            (410, Value::Null, Fail::Gone),
            (503, Value::Null, Fail::Server),
        ] {
            assert_eq!(outcome(answer(status, body), 0), Err(fail));
        }
    }

    #[test]
    fn a_wait_is_in_seconds_or_until_a_date() {
        let r = |after: &str| Response { status: 429, retry_after: Some(after.into()), date: Some("Sun, 27 Dec 2026 17:00:00 GMT".into()), body: Vec::new() };
        assert_eq!(outcome(Ok(r("7")), 0), Err(Fail::Wait(7000)));
        assert_eq!(outcome(Ok(r("Sun, 27 Dec 2026 17:01:00 GMT")), 0), Err(Fail::Wait(60_000)));
        assert_eq!(outcome(Ok(r("soon")), 0), Err(Fail::Wait(0)));
        let waits: Vec<u64> = (1..=12).map(|n| pause(n, 0.0)).collect();
        assert_eq!(&waits[..7], [2000, 4000, 8000, 16_000, 32_000, 64_000, 64_000]);
        assert_eq!(waits[11], 15 * MINUTE);
        assert!(pause(3, 0.9) > pause(3, 0.0));
    }

    #[test]
    fn foreign_text_becomes_one_plain_line() {
        assert_eq!(plain("  Boats\r\n\tand \u{202e}<b>tides</b>\u{200b} \u{200c} \u{0} ", 100), "Boats and <b>tides</b>");
        assert_eq!(plain("one two three", 8), "one two\u{2026}");
        assert_eq!(plain("one two", 7), "one two");
        assert_eq!(plain("\u{200b}", 7), "");
    }
}
