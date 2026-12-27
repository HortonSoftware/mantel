//! The application of the person, and the tokens that Discord gives for it.
//! After <https://docs.discord.com/developers/topics/oauth2>.

use crate::rpc::{code, Fault};
use mantel_google::api::{outcome, Fail};
use mantel_google::http::{query, Method, Request, Web};
use mantel_google::keep::Secret;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// `rpc` is for the call itself, the others for hearing and changing the voice settings.
pub const SCOPES: [&str; 3] = ["rpc", "rpc.voice.read", WRITE];
pub const WRITE: &str = "rpc.voice.write";
/// Has to be entered in the application, or Discord gives no code. Nothing ever goes there.
pub const REDIRECT: &str = "http://127.0.0.1";
/// Where a person makes an application.
pub const PAGE: &str = "https://discord.com/developers/applications";
const HOUR: u64 = 60 * 60 * 1000;

/// Where tokens come from. Tests have a place of their own.
#[derive(Clone, Debug)]
pub struct Places {
    pub token: String,
    pub revoke: String,
}
impl Places {
    pub fn discord() -> Self {
        Self { token: "https://discord.com/api/oauth2/token".into(), revoke: "https://discord.com/api/oauth2/token/revoke".into() }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Client {
    pub id: String,
    pub secret: Secret,
}
impl Client {
    pub fn new(id: &str, secret: &str) -> Result<Client, &'static str> {
        let (id, secret) = (id.trim(), secret.trim());
        if !(15..=22).contains(&id.len()) || !id.bytes().all(|b| b.is_ascii_digit()) {
            return Err("A client ID is a long number.");
        }
        if secret.is_empty() || secret.len() > 512 || !secret.bytes().all(|b| b.is_ascii_graphic()) {
            return Err("The client secret is missing.");
        }
        Ok(Client { id: id.into(), secret: Secret::new(secret) })
    }
}

/// Lies on the disk, protected by Windows.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Account {
    pub access: Secret,
    pub until: u64,
    pub refresh: Secret,
}
impl Account {
    pub fn is_fresh(&self, now: u64) -> bool {
        self.until > now + HOUR
    }
}

/// Why something was not done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    NoClient,
    /// Nobody has allowed it yet.
    SignedOut,
    /// It was allowed, and is not any more.
    Expired,
    /// Discord does not know the application, or the secret is wrong.
    BadClient,
    /// Discord does not open its calls to this application.
    Closed,
    /// The person said no.
    Denied,
    /// The application has no redirect.
    Redirect,
    Cancelled,
    TimedOut,
    /// Discord does not run here.
    Absent,
    /// The server of Discord cannot be reached.
    Unreachable,
    NoCall,
    /// Such as somebody who has left.
    Missing,
    /// This part was not allowed.
    NotAllowed,
    Disk,
    Failed,
}

impl Why {
    pub fn code(self) -> &'static str {
        match self {
            Why::NoClient => "no_client",
            Why::SignedOut => "signed_out",
            Why::Expired => "expired",
            Why::BadClient => "bad_client",
            Why::Closed => "closed",
            Why::Denied => "denied",
            Why::Redirect => "redirect",
            Why::Cancelled => "cancelled",
            Why::TimedOut => "timed_out",
            Why::Absent => "absent",
            Why::Unreachable => "unreachable",
            Why::NoCall => "no_call",
            Why::Missing => "gone",
            Why::NotAllowed => "not_allowed",
            Why::Disk => "disk",
            Why::Failed => "discord",
        }
    }
    pub fn text(self) -> &'static str {
        match self {
            Why::NoClient => "Set up Discord first.",
            Why::SignedOut => "Sign in to Discord first.",
            Why::Expired => "Discord has ended the sign-in. Sign in again.",
            Why::BadClient => "Discord does not know this client ID and secret.",
            Why::Closed => "Discord does not let this application see calls.",
            Why::Denied => "It was not allowed in Discord.",
            Why::Redirect => "The application needs the redirect http://127.0.0.1.",
            Why::Cancelled => "The sign-in was cancelled.",
            Why::TimedOut => "Discord did not answer.",
            Why::Absent => "Discord is not open.",
            Why::Unreachable => "Discord cannot be reached.",
            Why::NoCall => "There is no call.",
            Why::Missing => "That is not there any more.",
            Why::NotAllowed => "Discord does not allow this.",
            Why::Disk => "It could not be written to the disk.",
            Why::Failed => "Discord refused. Try again.",
        }
    }
}

impl From<Fault> for Why {
    fn from(f: Fault) -> Self {
        match f {
            Fault::Absent => Why::Absent,
            Fault::Ended(Some(code::INVALID_CLIENT)) => Why::BadClient,
            Fault::Ended(Some(code::TOKEN_GONE)) => Why::Expired,
            Fault::Ended(None) => Why::Absent,
            // Such as too many questions. Not again at once.
            Fault::Ended(Some(_)) => Why::Failed,
            Fault::TimedOut => Why::TimedOut,
            Fault::No { code: code::NO_PERMISSION, .. } => Why::NotAllowed,
            Fault::No { code: code::UNKNOWN_CLIENT, .. } => Why::BadClient,
            Fault::No { code: code::BAD_TOKEN, .. } => Why::Expired,
            Fault::No { .. } => Why::Failed,
        }
    }
}

/// What a no to the question for permission means. Discord hands on the words of OAuth, without documenting which come when.
pub fn refused(f: Fault) -> Why {
    match &f {
        Fault::No { about, .. } if about.contains("access_denied") => Why::Denied,
        Fault::No { about, .. } if about.contains("redirect") => Why::Redirect,
        Fault::No { about, .. } if about.contains("scope") || about.contains("tester") => Why::Closed,
        Fault::No { code: code::NO_PERMISSION, .. } => Why::Closed,
        _ => f.into(),
    }
}

fn form(web: &dyn Web, url: &str, client: &Client, pairs: &[(&str, &str)], now: u64) -> Result<Value, Fail> {
    let mut all = vec![("client_id", client.id.as_str()), ("client_secret", client.secret.show())];
    all.extend(pairs);
    let headers = vec![("Content-Type", "application/x-www-form-urlencoded".into())];
    outcome(web.send(&Request { method: Method::Post, url: url.into(), headers, body: query(&all).into_bytes() }), now)
}

fn account(v: &Value, old: Option<&Secret>, now: u64) -> Option<Account> {
    let word = |k: &str| v[k].as_str().filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_graphic())).map(Secret::new);
    let seconds = v["expires_in"].as_u64().unwrap_or(0).min(365 * 24 * 3600);
    Some(Account { access: word("access_token")?, until: now + seconds * 1000, refresh: word("refresh_token").or_else(|| old.cloned())? })
}

/// Changes the code that Discord gave into tokens.
pub fn exchange(web: &dyn Web, places: &Places, client: &Client, code: &str, now: u64) -> Result<Account, Why> {
    let r = form(web, &places.token, client, &[("grant_type", "authorization_code"), ("code", code), ("redirect_uri", REDIRECT)], now);
    let v = r.map_err(|f| match f {
        Fail::Unreachable | Fail::Lost | Fail::Server | Fail::Wait(_) => Why::Unreachable,
        Fail::BadClient => Why::BadClient,
        // All else in this request is ours.
        Fail::Refused(400, reason) if reason == "invalid_request" => Why::Redirect,
        _ => Why::Failed,
    })?;
    account(&v, None, now).ok_or(Why::Failed)
}

pub fn renew(web: &dyn Web, places: &Places, client: &Client, old: &Account, now: u64) -> Result<Account, Why> {
    let v = form(web, &places.token, client, &[("grant_type", "refresh_token"), ("refresh_token", old.refresh.show())], now).map_err(|f| match f {
        Fail::SignedOut => Why::Expired,
        Fail::BadClient => Why::BadClient,
        // A no in the words of OAuth. One without is from something in between, such as a filter that wants to see a browser.
        Fail::Refused(_, reason) if !reason.is_empty() => Why::Expired,
        // Trouble that may pass.
        _ => Why::Unreachable,
    })?;
    account(&v, Some(&old.refresh), now).ok_or(Why::Unreachable)
}

/// True if Discord has surely forgotten the permission.
pub fn revoke(web: &dyn Web, places: &Places, client: &Client, account: &Account) -> bool {
    match form(web, &places.revoke, client, &[("token", account.refresh.show()), ("token_type_hint", "refresh_token")], 0) {
        // An answer without words is fine too.
        Ok(_) | Err(Fail::Odd) => true,
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_client_is_a_number_and_a_word() {
        assert!(Client::new(" 100000000000000001\n", " made-up ").is_ok());
        for (id, secret) in [("", "x"), ("12", "x"), ("10000000000000000a", "x"), ("100000000000000001", " "), ("100000000000000001", "two words")] {
            assert!(Client::new(id, secret).is_err(), "{id} {secret}");
        }
        let c = Client::new("100000000000000001", "made-up").unwrap();
        assert!(!format!("{c:?}").contains("made-up"));
    }

    #[test]
    fn only_a_no_of_discord_ends_the_sign_in() {
        struct Says(u16, &'static str);
        impl Web for Says {
            fn send(&self, _: &Request) -> Result<mantel_google::http::Response, mantel_google::http::NetError> {
                Ok(mantel_google::http::Response { status: self.0, body: self.1.into(), ..Default::default() })
            }
        }
        let client = Client::new("100000000000000001", "made-up").unwrap();
        let old = Account { access: Secret::new("a"), until: 0, refresh: Secret::new("r") };
        for (status, body, why) in [
            (400, r#"{"error":"invalid_grant"}"#, Why::Expired),
            (400, r#"{"error":"invalid_scope"}"#, Why::Expired),
            (401, r#"{"error":"invalid_client"}"#, Why::BadClient),
            (403, "<html>Are you a person?</html>", Why::Unreachable),
            (429, "{}", Why::Unreachable),
            (502, "", Why::Unreachable),
        ] {
            assert_eq!(renew(&Says(status, body), &Places::discord(), &client, &old, 0).err(), Some(why), "{status} {body}");
        }
    }

    #[test]
    fn a_no_is_told_in_plain_words() {
        let no = |code, about: &str| Fault::No { code, about: about.into() };
        assert_eq!(refused(no(5000, "oauth2 error: access_denied")), Why::Denied);
        assert_eq!(refused(no(5000, "oauth2 error: invalid_scope: the requested scope is invalid")), Why::Closed);
        assert_eq!(refused(no(5000, "invalid_request: missing \"redirect_uri\"")), Why::Redirect);
        assert_eq!(refused(no(4006, "")), Why::Closed);
        assert_eq!(refused(no(1000, "")), Why::Failed);
        assert_eq!(refused(Fault::Ended(Some(4000))), Why::BadClient);
    }
}
