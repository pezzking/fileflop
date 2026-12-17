//! Sign-in through an OpenID Connect provider.
//!
//! The authorization-code flow with PKCE is used: `start` gives the provider's sign-in address for
//! the person's browser, the provider sends the browser back to Fileflop's `/oidc/callback`, and
//! `finish` exchanges the code that comes back for an ID token directly with the provider.
//!
//! The signature of the ID token is NOT verified. The token is received straight from the token
//! endpoint over TLS, and OpenID Connect Core 3.1.3.7 allows the TLS server validation to stand in
//! for the signature check in that case. This is also why an http:// provider is refused unless it
//! runs on the same machine, and why redirects from the provider's endpoints are never followed.

use std::io::Read;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use serde_json::Value;
use sha2::{Digest, Sha256};

/// The time limit of every request to the provider.
pub const HTTP_TIMEOUT_SECONDS: u64 = 15;

/// How much the clock of the server may differ from the provider's.
const CLOCK_DIFFERENCE_SECONDS: f64 = 60.0;
/// The most that is read of any answer from the provider.
const MOST_ANSWER_BYTES: u64 = 1024 * 1024;
/// The most that is kept of a text the provider (or the browser) sent, when it goes into a message.
const MOST_MESSAGE_CHARACTERS: usize = 200;

const UNREADABLE_IDENTITY: &str = "The sign-in provider sent an identity that could not be read.";

/// What an admin sets in the control panel (Sign-in).
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Config {
    pub issuer: String,
    pub client_id: String,
    pub client_secret: String,
    /// A CA certificate (PEM) inside the data folder, for a provider whose certificate a private CA made.
    pub ca_file: String,
}

/// Who signed in.
#[derive(Clone, Debug, PartialEq)]
pub struct Identity {
    /// The issuer as set, without spaces around it and without a trailing slash, so that
    /// issuer + subject stays the same key however the address was typed.
    pub issuer: String,
    pub subject: String,
    pub name: String,
    pub email: String,
    /// The provider says it didn't check the e-mail address.
    pub email_unchecked: bool,
    /// The names in the `groups` claim; None when the provider sent none (groups are then left as they are).
    pub groups: Option<Vec<String>>,
    /// The value of the claim the join with the directory compares (`ldap::Settings::join_claim`), when it
    /// was asked for and the token has it as text that isn't empty (and not overly long); else None.
    pub join_value: Option<String>,
    /// The value of the claim the list of people who may sign in is compared with
    /// (`Provider::username_claim_used`), as text that isn't empty (nor overly long); else None.
    pub username: Option<String>,
}

/// The claim that list is compared with when `FILEFLOP_OIDC_USERNAME_CLAIM` names no other.
pub const USERNAME_CLAIM: &str = "preferred_username";

/// Ok for https issuers; http only when the host is loopback (127.0.0.1, ::1, localhost).
/// The error is a plain sentence that can be shown as it is.
pub fn check_issuer(issuer: &str) -> Result<(), String> {
    let problem = match inspect_address(issuer.trim(), false) {
        Ok(()) => return Ok(()),
        Err(problem) => problem,
    };
    Err(match problem {
        AddressProblem::Empty => "Enter the address of your sign-in provider in the control panel (Sign-in).",
        AddressProblem::NotWeb => "The address of the sign-in provider must start with https://.",
        AddressProblem::NotSecure => {
            "The address of the sign-in provider must start with https://. \
             An http:// address only works for a provider on the same machine as Fileflop."
        }
        AddressProblem::Malformed => {
            "The address of the sign-in provider is not a valid web address. \
             It looks like https://login.example.com."
        }
    }
    .to_owned())
}

fn seconds_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_secs())
        .unwrap_or(0)
}

fn without_slash(address: &str) -> &str {
    address.strip_suffix('/').unwrap_or(address)
}

// ---------------------------------------------------------------------------------------------
// Addresses
// ---------------------------------------------------------------------------------------------

enum AddressProblem {
    Empty,
    /// Not http:// or https://.
    NotWeb,
    Malformed,
    /// http:// to a host that is not this computer.
    NotSecure,
}

/// The https-or-loopback rule. It is deliberately stricter than a browser: no user name, no
/// backslash, no spaces, no fragment, and only plain host names, so that the host that is judged
/// here is certainly the host the request goes to.
fn inspect_address(address: &str, query_allowed: bool) -> Result<(), AddressProblem> {
    if address.is_empty() {
        return Err(AddressProblem::Empty);
    }
    let (secure, rest) = if let Some(rest) = strip_start(address, "https://") {
        (true, rest)
    } else if let Some(rest) = strip_start(address, "http://") {
        (false, rest)
    } else {
        return Err(AddressProblem::NotWeb);
    };
    if address
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || c == '\\' || c == '#')
    {
        return Err(AddressProblem::Malformed);
    }
    let (authority, tail) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
    if !query_allowed && tail.contains('?') {
        return Err(AddressProblem::Malformed);
    }
    let (host, port, bracketed) = if let Some(inside) = authority.strip_prefix('[') {
        let (host, after) = inside.split_once(']').ok_or(AddressProblem::Malformed)?;
        let port = match after {
            "" => None,
            _ => Some(after.strip_prefix(':').ok_or(AddressProblem::Malformed)?),
        };
        (host, port, true)
    } else {
        match authority.rsplit_once(':') {
            Some((host, port)) => (host, Some(port), false),
            None => (authority, None, false),
        }
    };
    if port.is_some_and(|port| port.parse::<u16>().is_err() || port.starts_with('+')) {
        return Err(AddressProblem::Malformed);
    }
    let host_is_plain = if bracketed {
        host.chars()
            .all(|c| c.is_ascii_hexdigit() || c == ':' || c == '.')
    } else {
        host.chars()
            .all(|c| c.is_alphanumeric() || c == '-' || c == '.')
    };
    if host.is_empty() || !host_is_plain {
        return Err(AddressProblem::Malformed);
    }
    let loopback = if bracketed {
        host == "::1"
    } else {
        host == "127.0.0.1" || host.eq_ignore_ascii_case("localhost")
    };
    if secure || loopback {
        Ok(())
    } else {
        Err(AddressProblem::NotSecure)
    }
}

/// `text` without `start` at its beginning, whatever the case of the letters.
fn strip_start<'a>(text: &'a str, start: &str) -> Option<&'a str> {
    let beginning = text.get(..start.len())?;
    beginning
        .eq_ignore_ascii_case(start)
        .then(|| &text[start.len()..])
}

/// The provider's sign-in address with our parameters added.
fn sign_in_address(endpoint: &str, parameters: &[(&str, &str)]) -> String {
    let mut address = endpoint.to_owned();
    for (name, value) in parameters {
        if !address.contains('?') {
            address.push('?');
        } else if !address.ends_with('?') && !address.ends_with('&') {
            address.push('&');
        }
        address.push_str(&percent_encode(name));
        address.push('=');
        address.push_str(&percent_encode(value));
    }
    address
}

/// Everything except letters, digits and `-._~` becomes %XX.
fn percent_encode(text: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut encoded = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            encoded.push(byte as char);
        } else {
            encoded.push('%');
            encoded.push(HEX[usize::from(byte >> 4)] as char);
            encoded.push(HEX[usize::from(byte & 15)] as char);
        }
    }
    encoded
}

/// The reverse of `percent_encode`; `+` is a space, as in a form.
fn percent_decode(text: &str) -> String {
    fn digit(byte: u8) -> Option<u8> {
        (byte as char).to_digit(16).map(|value| value as u8)
    }
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let pair = match (bytes[at], bytes.get(at + 1), bytes.get(at + 2)) {
            (b'%', Some(&high), Some(&low)) => digit(high).zip(digit(low)),
            _ => None,
        };
        match pair {
            Some((high, low)) => {
                decoded.push(high << 4 | low);
                at += 3;
            }
            None => {
                decoded.push(if bytes[at] == b'+' { b' ' } else { bytes[at] });
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

/// "a=1&b=2" as pairs, decoded.
fn parse_query(query: &str) -> Vec<(String, String)> {
    query
        .split('&')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let (name, value) = part.split_once('=').unwrap_or((part, ""));
            (percent_decode(name), percent_decode(value))
        })
        .collect()
}

fn parameter<'a>(pairs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    pairs
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

// ---------------------------------------------------------------------------------------------
// Texts
// ---------------------------------------------------------------------------------------------

/// A text from outside on one line, without control characters and not too long.
fn clean_text(text: &str) -> String {
    let words: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .collect();
    let line = words.join(" ");
    if line.chars().count() > MOST_MESSAGE_CHARACTERS {
        let mut short: String = line.chars().take(MOST_MESSAGE_CHARACTERS).collect();
        short.push('…');
        short
    } else {
        line
    }
}

/// `text` ending as a sentence.
fn sentence(mut text: String) -> String {
    if !text.ends_with(['.', '!', '?', '…']) {
        text.push('.');
    }
    text
}

/// 32 random bytes as URL-safe text (43 characters).
fn random_text() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)
        .map_err(|_| "Fileflop could not prepare a safe sign-in.".to_owned())?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

/// The PKCE challenge of a verifier (method S256).
fn code_challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// Comparing without stopping at the first difference.
fn same_text(left: &str, right: &str) -> bool {
    left.len() == right.len()
        && left
            .bytes()
            .zip(right.bytes())
            .fold(0u8, |sum, (a, b)| sum | (a ^ b))
            == 0
}

// ---------------------------------------------------------------------------------------------
// Requests to the provider
// ---------------------------------------------------------------------------------------------

/// Every request has a time limit, and a redirect is never followed: it could lead away from the
/// address that passed the https-or-loopback rule. `ca_file`: the CA certificate trusted there instead of the
/// public ones (empty: those).
fn http_agent(ca_file: &str) -> Result<ureq::Agent, String> {
    let limit = Duration::from_secs(HTTP_TIMEOUT_SECONDS);
    let mut agent = ureq::AgentBuilder::new()
        .timeout_connect(limit)
        .timeout(limit)
        .redirects(0)
        .user_agent("Fileflop");
    if let Some(tls) = crate::ca::tls_config(ca_file)? {
        agent = agent.tls_config(tls);
    }
    Ok(agent.build())
}

fn read_json(response: ureq::Response) -> Option<Value> {
    let value: Value =
        serde_json::from_reader(response.into_reader().take(MOST_ANSWER_BYTES)).ok()?;
    value.is_object().then_some(value)
}

struct Provider {
    authorization_endpoint: String,
    token_endpoint: String,
}

fn discover(agent: &ureq::Agent, issuer: &str) -> Result<Provider, String> {
    const UNREADABLE: &str = "The sign-in provider's answer could not be read. \
                              Check the address of the sign-in provider in the control panel (Sign-in).";
    let address = format!("{issuer}/.well-known/openid-configuration");
    let response = match agent.get(&address).set("Accept", "application/json").call() {
        Ok(response) if response.status() == 200 => response,
        Ok(_) | Err(ureq::Error::Status(..)) => {
            return Err("The sign-in provider did not answer as expected. \
                        Check the address of the sign-in provider in the control panel (Sign-in)."
                .to_owned());
        }
        Err(e) => {
            if let Some(fault) = crate::ca::certificate_fault(&e) {
                return Err(format!("{} An admin does that in the control panel (Sign-in).", crate::ca::refused("The sign-in provider's", &fault)));
            }
            return Err("Fileflop could not reach the sign-in provider. \
                        Check its address in the control panel (Sign-in) and your internet connection."
                .to_owned());
        }
    };
    let document = read_json(response).ok_or(UNREADABLE)?;
    let text = |name: &str| document.get(name).and_then(Value::as_str).ok_or(UNREADABLE);

    if without_slash(text("issuer")?) != issuer {
        return Err(
            "The sign-in provider names itself differently than the address in the control panel (Sign-in). \
                    Check the address of the sign-in provider in the control panel (Sign-in)."
                .to_owned(),
        );
    }
    let provider = Provider {
        authorization_endpoint: text("authorization_endpoint")?.to_owned(),
        token_endpoint: text("token_endpoint")?.to_owned(),
    };
    for endpoint in [&provider.authorization_endpoint, &provider.token_endpoint] {
        if inspect_address(endpoint, true).is_err() {
            return Err("The sign-in provider uses an address that is not safe, \
                        so the sign-in was stopped."
                .to_owned());
        }
    }
    Ok(provider)
}

/// Exchanges the code for the ID token. The client secret is sent only when there is one.
fn exchange_code(
    agent: &ureq::Agent,
    token_endpoint: &str,
    form: &[(&str, &str)],
    client_secret: &str,
) -> Result<String, String> {
    const NO_IDENTITY: &str = "The sign-in provider did not send an identity. \
                               Check that it supports OpenID Connect.";
    let mut form = form.to_vec();
    if !client_secret.is_empty() {
        form.push(("client_secret", client_secret));
    }
    let request = agent.post(token_endpoint).set("Accept", "application/json");
    let response = match request.send_form(&form) {
        Ok(response) if response.status() == 200 => response,
        Ok(response) => return Err(refusal(response.status(), response, client_secret)),
        Err(ureq::Error::Status(status, response)) => {
            return Err(refusal(status, response, client_secret));
        }
        Err(_) => {
            return Err(
                "Fileflop could not reach the sign-in provider to finish the sign-in. \
                        Check your internet connection and try again."
                    .to_owned(),
            );
        }
    };
    let answer = read_json(response).ok_or(NO_IDENTITY)?;
    match answer.get("id_token").and_then(Value::as_str) {
        Some(id_token) if !id_token.is_empty() => Ok(id_token.to_owned()),
        _ => Err(NO_IDENTITY.to_owned()),
    }
}

/// The message for an answer of the token endpoint that is not 200, with the provider's own words
/// when it sent any.
fn refusal(status: u16, response: ureq::Response, client_secret: &str) -> String {
    let answer = read_json(response);
    let words = ["error_description", "error"].iter().find_map(|name| {
        let text = clean_text(answer.as_ref()?.get(name)?.as_str()?);
        (!text.is_empty()).then_some(text)
    });
    match words {
        Some(words) => {
            // A provider should never repeat the secret; if one does, it is not shown.
            let words = if client_secret.is_empty() {
                words
            } else {
                words.replace(client_secret, "***")
            };
            format!(
                "The sign-in provider refused the sign-in: {}",
                sentence(words)
            )
        }
        None => format!("The sign-in provider refused the sign-in (answer {status})."),
    }
}

// ---------------------------------------------------------------------------------------------
// The answer the browser brings back
// ---------------------------------------------------------------------------------------------

/// Said when the provider doesn't take the scope `groups` Fileflop asked for.
pub const GROUPS_SCOPE_REFUSED: &str = "The sign-in provider doesn't know the scope \"groups\" that Fileflop asked for, so nobody can sign in there now. An admin can switch off asking for it in the control panel (Sign-in), or let the provider hand it out.";

/// What the callback says: the code, or what went wrong. `asked_groups`: the scope `groups` was asked for.
fn read_callback(query: &[(String, String)], state: &str, asked_groups: bool) -> Result<String, String> {
    if let Some(error) = parameter(query, "error") {
        if asked_groups && error.trim() == "invalid_scope" {
            return Err(GROUPS_SCOPE_REFUSED.to_owned());
        }
        let description = clean_text(parameter(query, "error_description").unwrap_or(""));
        let error = clean_text(error);
        return Err(if !description.is_empty() {
            format!(
                "The sign-in provider did not sign you in: {}",
                sentence(description)
            )
        } else if !error.is_empty() {
            format!("The sign-in provider did not sign you in ({error}).")
        } else {
            "The sign-in provider did not sign you in.".to_owned()
        });
    }
    if !parameter(query, "state").is_some_and(|given| same_text(given, state)) {
        return Err(
            "The answer of the browser does not belong to this sign-in. \
                    Please try again."
                .to_owned(),
        );
    }
    match parameter(query, "code") {
        Some(code) if !code.is_empty() => Ok(code.to_owned()),
        _ => Err("The sign-in provider did not send a sign-in code. Please try again.".to_owned()),
    }
}

// ---------------------------------------------------------------------------------------------
// The ID token
// ---------------------------------------------------------------------------------------------

/// Reads the ID token and checks what it claims. The signature is NOT verified: the token came
/// straight from the token endpoint over TLS, which OpenID Connect Core 3.1.3.7 allows.
fn identity_from_token(
    id_token: &str,
    issuer: &str,
    client_id: &str,
    nonce: &str,
    now: u64,
    join_claim: &str,
    username_claim: &str,
) -> Result<Identity, String> {
    let mut parts = id_token.split('.');
    let payload = match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(_header), Some(payload), Some(_signature), None) => payload,
        _ => return Err(UNREADABLE_IDENTITY.to_owned()),
    };
    let bytes = URL_SAFE_NO_PAD
        .decode(payload.trim_end_matches('='))
        .map_err(|_| UNREADABLE_IDENTITY.to_owned())?;
    let claims: Value =
        serde_json::from_slice(&bytes).map_err(|_| UNREADABLE_IDENTITY.to_owned())?;
    if !claims.is_object() {
        return Err(UNREADABLE_IDENTITY.to_owned());
    }
    let text = |name: &str| claims.get(name).and_then(Value::as_str).unwrap_or("");

    if claims.get("iss").and_then(Value::as_str).map(without_slash) != Some(issuer) {
        return Err(
            "The identity comes from another sign-in provider than the one in the control panel (Sign-in).".to_owned(),
        );
    }
    let for_this_app = match claims.get("aud") {
        Some(Value::String(audience)) => audience == client_id,
        Some(Value::Array(audiences)) => audiences
            .iter()
            .any(|audience| audience.as_str() == Some(client_id)),
        _ => false,
    };
    if !for_this_app {
        return Err("The identity was made for another app, not for Fileflop. \
                    Check the client ID in the control panel (Sign-in)."
            .to_owned());
    }
    let still_valid = claims
        .get("exp")
        .and_then(Value::as_f64)
        .is_some_and(|expires| expires + CLOCK_DIFFERENCE_SECONDS > now as f64);
    if !still_valid {
        return Err(
            "The identity from the sign-in provider is no longer valid. \
                    Check the clock of the server and try again."
                .to_owned(),
        );
    }
    if !same_text(text("nonce"), nonce) {
        return Err("The identity does not belong to this sign-in. Please try again.".to_owned());
    }
    let subject = text("sub");
    if subject.is_empty() {
        return Err("The identity from the sign-in provider does not say who you are.".to_owned());
    }

    let email = text("email").trim();
    let name = [text("name"), text("preferred_username"), email]
        .into_iter()
        .map(str::trim)
        .find(|candidate| !candidate.is_empty())
        .unwrap_or(subject);
    let groups = match claims.get("groups") {
        Some(Value::Array(list)) => Some(list.iter().filter_map(Value::as_str).map(|g| g.trim().to_owned()).filter(|g| !g.is_empty()).take(1000).collect()),
        _ => None,
    };
    let value_of = |claim: &str| {
        Some(text(claim.trim()).trim())
            .filter(|v| !claim.trim().is_empty() && !v.is_empty() && v.chars().count() <= crate::ldap::MOST_JOIN_VALUE && !v.chars().any(char::is_control))
            .map(str::to_owned)
    };
    // (An e-mail address the provider says it didn't check names nobody: anyone could have typed it.)
    let unchecked = match claims.get("email_verified") {
        Some(Value::Bool(checked)) => !checked,
        Some(Value::String(checked)) => checked.trim().eq_ignore_ascii_case("false"),
        _ => false,
    };
    let names_someone = |claim: &str| if unchecked && claim.trim() == "email" { None } else { value_of(claim) };
    let (join_value, username) = (names_someone(join_claim), names_someone(username_claim));
    Ok(Identity {
        issuer: issuer.to_owned(),
        subject: subject.to_owned(),
        name: name.to_owned(),
        email: email.to_owned(),
        email_unchecked: unchecked,
        groups,
        join_value,
        username,
    })
}

// ---------------------------------------------------------------------------------------------
// Signing in from the page (the server version): the browser leaves for the provider and comes back
// to `redirect` on Fileflop's own address. Nothing waits in between: what is needed afterwards is
// kept in `Started`, by the server, under a random key the browser carries in a short-lived cookie.
// ---------------------------------------------------------------------------------------------

/// A sign-in on its way: where to send the browser, and what to keep until it comes back.
#[derive(Default)]
pub struct Started {
    pub address: String,
    pub state: String,
    pub nonce: String,
    pub verifier: String,
    /// The scope `groups` was asked for.
    pub groups: bool,
}

/// The scopes asked for: `groups` too when groups are wanted.
pub fn scopes(groups: bool) -> &'static str {
    if groups {
        "openid profile email groups"
    } else {
        "openid profile email"
    }
}

/// Starts a sign-in for a browser that will come back to `redirect`. `groups`: ask for the scope `groups`.
pub fn start(config: &Config, redirect: &str, groups: bool) -> Result<Started, String> {
    let issuer = without_slash(config.issuer.trim());
    check_issuer(issuer)?;
    let client_id = config.client_id.trim();
    if client_id.is_empty() {
        return Err("The client ID of the sign-in provider is missing. Ask an admin.".to_owned());
    }
    let provider = discover(&http_agent(&config.ca_file)?, issuer)?;
    let (state, nonce, verifier) = (random_text()?, random_text()?, random_text()?);
    let challenge = code_challenge(&verifier);
    let address = sign_in_address(
        &provider.authorization_endpoint,
        &[
            ("response_type", "code"),
            ("client_id", client_id),
            ("redirect_uri", redirect),
            ("scope", scopes(groups)),
            ("state", &state),
            ("nonce", &nonce),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
        ],
    );
    Ok(Started { address, state, nonce, verifier, groups })
}

/// Finishes a sign-in when the browser comes back with `query` (the part after "?"). `join_claim`: the
/// claim read for the join with the directory (empty: none); `username_claim`: the one read for the list of
/// people who may sign in.
pub fn finish(config: &Config, redirect: &str, query: &str, started: &Started, join_claim: &str, username_claim: &str) -> Result<Identity, String> {
    let issuer = without_slash(config.issuer.trim());
    let client_id = config.client_id.trim();
    let code = read_callback(&parse_query(query), &started.state, started.groups)?;
    let agent = http_agent(&config.ca_file)?;
    let provider = discover(&agent, issuer)?;
    let id_token = exchange_code(
        &agent,
        &provider.token_endpoint,
        &[
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("redirect_uri", redirect),
            ("client_id", client_id),
            ("code_verifier", &started.verifier),
        ],
        &config.client_secret,
    )?;
    identity_from_token(&id_token, issuer, client_id, &started.nonce, seconds_now(), join_claim, username_claim)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread;

    const CLIENT: &str = "fileflop";
    const GOOD_CODE: &str = "code-4f1e/+ &=";

    // ----- a fake provider on 127.0.0.1 -----

    /// How the fake provider departs from a well-behaved one.
    #[derive(Clone, Default)]
    struct Behaviour {
        /// Claims of the ID token that are replaced (or removed, with null).
        claims: Vec<(&'static str, Value)>,
        /// Fields of the discovery document that are replaced.
        discovery: Vec<(&'static str, Value)>,
        /// The state sent to the callback instead of the one that was given.
        callback_state: Option<&'static str>,
        /// `error` and `error_description` sent to the callback instead of a code.
        callback_error: Option<(&'static str, Option<&'static str>)>,
        /// The status and body the token endpoint answers with, whatever it is sent.
        token_answer: Option<(u16, String)>,
        /// The payload of the token is encoded with `=` padding.
        padded: bool,
        /// The provider names itself with a trailing slash (in discovery and in the token).
        slash: bool,
    }

    /// What the fake provider was sent.
    #[derive(Default)]
    struct Seen {
        authorize: Vec<(String, String)>,
        token_form: Vec<(String, String)>,
        token_calls: u32,
    }

    impl Seen {
        fn asked(&self, name: &str) -> String {
            parameter(&self.authorize, name).unwrap_or("").to_owned()
        }
        fn form(&self, name: &str) -> Option<String> {
            parameter(&self.token_form, name).map(str::to_owned)
        }
    }

    struct FakeProvider {
        issuer: String,
        seen: Arc<Mutex<Seen>>,
        stop: Arc<AtomicBool>,
        thread: Option<thread::JoinHandle<()>>,
    }

    impl FakeProvider {
        fn start(behaviour: Behaviour) -> FakeProvider {
            let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
            let port = server.server_addr().to_ip().unwrap().port();
            let issuer = format!("http://127.0.0.1:{port}");
            let seen = Arc::new(Mutex::new(Seen::default()));
            let stop = Arc::new(AtomicBool::new(false));
            let thread = {
                let (issuer, seen, stop) = (issuer.clone(), seen.clone(), stop.clone());
                thread::spawn(move || {
                    while !stop.load(Ordering::SeqCst) {
                        if let Ok(Some(request)) = server.recv_timeout(Duration::from_millis(20)) {
                            serve(request, &issuer, &behaviour, &seen);
                        }
                    }
                })
            };
            FakeProvider {
                issuer,
                seen,
                stop,
                thread: Some(thread),
            }
        }

        fn seen(&self) -> std::sync::MutexGuard<'_, Seen> {
            self.seen.lock().unwrap()
        }
    }

    impl Drop for FakeProvider {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    fn json_answer(status: u16, body: String) -> tiny_http::Response<std::io::Cursor<Vec<u8>>> {
        tiny_http::Response::from_string(body)
            .with_status_code(status)
            .with_header(
                tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..])
                    .unwrap(),
            )
    }

    fn replace(object: &mut Value, changes: &[(&'static str, Value)]) {
        let object = object.as_object_mut().unwrap();
        for (name, value) in changes {
            if value.is_null() {
                object.remove(*name);
            } else {
                object.insert((*name).to_owned(), value.clone());
            }
        }
    }

    /// header.payload.signature with a dummy signature.
    fn make_token(claims: &Value, padded: bool) -> String {
        use base64::engine::general_purpose::URL_SAFE;
        let header = json!({"alg": "RS256", "typ": "JWT", "kid": "fake"}).to_string();
        let payload = if padded {
            URL_SAFE.encode(claims.to_string())
        } else {
            URL_SAFE_NO_PAD.encode(claims.to_string())
        };
        format!(
            "{}.{}.{}",
            URL_SAFE_NO_PAD.encode(header),
            payload,
            URL_SAFE_NO_PAD.encode("dummy-signature")
        )
    }

    fn serve(request: tiny_http::Request, issuer: &str, behaviour: &Behaviour, seen: &Mutex<Seen>) {
        let mut request = request;
        let address = request.url().to_owned();
        let (path, query) = address.split_once('?').unwrap_or((&address, ""));
        let named = if behaviour.slash {
            format!("{issuer}/")
        } else {
            issuer.to_owned()
        };
        match path {
            "/.well-known/openid-configuration" => {
                let mut document = json!({
                    "issuer": named,
                    "authorization_endpoint": format!("{issuer}/authorize"),
                    "token_endpoint": format!("{issuer}/token"),
                    "jwks_uri": format!("{issuer}/keys"),
                });
                replace(&mut document, &behaviour.discovery);
                let _ = request.respond(json_answer(200, document.to_string()));
            }
            "/authorize" => {
                let asked = parse_query(query);
                let state = behaviour
                    .callback_state
                    .or(parameter(&asked, "state"))
                    .unwrap_or("")
                    .to_owned();
                let mut location = parameter(&asked, "redirect_uri").unwrap_or("").to_owned();
                match behaviour.callback_error {
                    Some((error, description)) => {
                        location.push_str(&format!("?error={}", percent_encode(error)));
                        if let Some(description) = description {
                            location.push_str("&error_description=");
                            location.push_str(&percent_encode(description));
                        }
                    }
                    None => location.push_str(&format!("?code={}", percent_encode(GOOD_CODE))),
                }
                location.push_str(&format!("&state={}", percent_encode(&state)));
                seen.lock().unwrap().authorize = asked;
                let _ = request.respond(tiny_http::Response::empty(302).with_header(
                    tiny_http::Header::from_bytes(&b"Location"[..], location.as_bytes()).unwrap(),
                ));
            }
            "/token" => {
                let mut body = String::new();
                request.as_reader().read_to_string(&mut body).unwrap();
                let form = parse_query(&body);
                let (challenge, nonce, redirect, client) = {
                    let mut seen = seen.lock().unwrap();
                    seen.token_form = form.clone();
                    seen.token_calls += 1;
                    (
                        seen.asked("code_challenge"),
                        seen.asked("nonce"),
                        seen.asked("redirect_uri"),
                        seen.asked("client_id"),
                    )
                };
                let refuse = |description: &str| {
                    json_answer(
                        400,
                        json!({"error": "invalid_grant", "error_description": description})
                            .to_string(),
                    )
                };
                let given = |name: &str| parameter(&form, name).unwrap_or("").to_owned();
                let answer = if let Some((status, body)) = &behaviour.token_answer {
                    json_answer(*status, body.clone())
                } else if *request.method() != tiny_http::Method::Post
                    || given("grant_type") != "authorization_code"
                {
                    refuse("Not an authorization-code request")
                } else if given("code") != GOOD_CODE {
                    refuse("The code is not known")
                } else if given("redirect_uri") != redirect || given("client_id") != client {
                    refuse("The request does not match the sign-in")
                } else if challenge.is_empty()
                    || code_challenge(&given("code_verifier")) != challenge
                {
                    refuse("The PKCE verifier does not match the challenge")
                } else {
                    let mut claims = json!({
                        "iss": named,
                        "aud": client,
                        "sub": "user-42",
                        "exp": seconds_now() + 300,
                        "iat": seconds_now(),
                        "nonce": nonce,
                        "name": "Alice Example",
                        "preferred_username": "alice",
                        "email": "alice@example.com",
                    });
                    replace(&mut claims, &behaviour.claims);
                    let token = make_token(&claims, behaviour.padded);
                    json_answer(
                        200,
                        json!({"access_token": "access-abc", "token_type": "Bearer", "id_token": token})
                            .to_string(),
                    )
                };
                let _ = request.respond(answer);
            }
            _ => {
                let _ = request.respond(tiny_http::Response::empty(404));
            }
        }
    }

    // ----- helpers -----

    const REDIRECT: &str = "https://files.example.com/oidc/callback";

    /// Plays the browser at the provider: gives where the provider sends it back (the part after "?").
    fn visit(address: &str) -> String {
        let agent = ureq::AgentBuilder::new().redirects(0).timeout(Duration::from_secs(10)).build();
        let response = match agent.get(address).call() {
            Ok(response) | Err(ureq::Error::Status(_, response)) => response,
            Err(e) => panic!("the fake provider answers: {e}"),
        };
        let location = response.header("Location").unwrap_or("").to_owned();
        assert!(location.starts_with(REDIRECT), "{location}");
        location.split_once('?').map(|(_, q)| q.to_owned()).unwrap_or_default()
    }

    struct Outcome {
        result: Result<Identity, String>,
        provider: FakeProvider,
        /// Whether the browser was sent to the provider.
        visited: bool,
    }

    fn sign_in(config: &Config) -> (Result<Identity, String>, bool) {
        sign_in_asking(config, false)
    }

    /// `groups`: the scope `groups` is asked for too.
    fn sign_in_asking(config: &Config, groups: bool) -> (Result<Identity, String>, bool) {
        match start(config, REDIRECT, groups) {
            Ok(started) => (finish(config, REDIRECT, &visit(&started.address), &started, "", USERNAME_CLAIM), true),
            Err(problem) => (Err(problem), false),
        }
    }

    fn run_with(behaviour: Behaviour, change: impl FnOnce(&mut Config)) -> Outcome {
        let provider = FakeProvider::start(behaviour);
        let mut config = Config { issuer: provider.issuer.clone(), client_id: CLIENT.to_owned(), client_secret: String::new(), ca_file: String::new() };
        change(&mut config);
        let (result, visited) = sign_in(&config);
        Outcome { result, provider, visited }
    }

    fn run(behaviour: Behaviour) -> Outcome {
        run_with(behaviour, |_| {})
    }

    fn claim(name: &'static str, value: Value) -> Behaviour {
        Behaviour {
            claims: vec![(name, value)],
            ..Behaviour::default()
        }
    }

    // ----- the whole flow -----

    #[test]
    fn the_scope_groups_is_asked_only_when_wanted_and_its_refusal_is_said() {
        let provider = FakeProvider::start(Behaviour::default());
        let config = Config { issuer: provider.issuer.clone(), client_id: CLIENT.to_owned(), client_secret: String::new(), ca_file: String::new() };
        let (result, _) = sign_in_asking(&config, true);
        assert!(result.is_ok());
        assert_eq!(provider.seen().asked("scope"), "openid profile email groups");
        let (_, _) = sign_in_asking(&config, false);
        assert_eq!(provider.seen().asked("scope"), "openid profile email", "not asked when not wanted");
        // A provider that doesn't hand out the scope: said plainly, with what an admin can do.
        let refusing = FakeProvider::start(Behaviour { callback_error: Some(("invalid_scope", Some("Invalid scopes: groups"))), ..Behaviour::default() });
        let config = Config { issuer: refusing.issuer.clone(), client_id: CLIENT.to_owned(), client_secret: String::new(), ca_file: String::new() };
        let e = sign_in_asking(&config, true).0.unwrap_err();
        assert_eq!(e, GROUPS_SCOPE_REFUSED);
        assert!(e.contains("switch off asking for it") && e.contains("control panel"));
        // Not asked: the provider's own words, as for any other refusal.
        let e = sign_in_asking(&config, false).0.unwrap_err();
        assert!(e.contains("Invalid scopes") && e != GROUPS_SCOPE_REFUSED, "{e}");
    }

    #[test]
    fn happy_path_gives_the_identity() {
        let outcome = run(Behaviour::default());
        assert_eq!(
            outcome.result,
            Ok(Identity {
                issuer: outcome.provider.issuer.clone(),
                subject: "user-42".to_owned(),
                name: "Alice Example".to_owned(),
                email: "alice@example.com".to_owned(),
                email_unchecked: false,
                groups: None,
                join_value: None,
                username: Some("alice".to_owned()),
            })
        );
    }

    #[test]
    fn groups_come_from_their_claim() {
        let outcome = run(claim("groups", json!(["Designers", " ", 7, "staff"])));
        assert_eq!(outcome.result.map(|i| i.groups), Ok(Some(vec!["Designers".to_owned(), "staff".to_owned()])));

        let seen = outcome.provider.seen();
        assert_eq!(seen.asked("response_type"), "code");
        assert_eq!(seen.asked("client_id"), CLIENT);
        assert_eq!(seen.asked("redirect_uri"), REDIRECT);
        assert_eq!(seen.asked("scope"), "openid profile email");
        assert_eq!(seen.asked("code_challenge_method"), "S256");
        assert!(seen.asked("state").len() >= 43);
        assert!(seen.asked("nonce").len() >= 43);
        assert_ne!(seen.asked("state"), seen.asked("nonce"));

        assert_eq!(seen.token_calls, 1);
        assert_eq!(
            seen.form("grant_type").as_deref(),
            Some("authorization_code")
        );
        assert_eq!(seen.form("code").as_deref(), Some(GOOD_CODE));
        assert_eq!(
            seen.form("redirect_uri"),
            Some(REDIRECT.to_owned())
        );
        assert_eq!(seen.form("client_id").as_deref(), Some(CLIENT));
        assert_eq!(
            seen.form("client_secret"),
            None,
            "no secret is sent when there is none"
        );
    }

    #[test]
    fn pkce_the_real_verifier_passes() {
        let outcome = run(Behaviour::default());
        assert!(outcome.result.is_ok());
        let seen = outcome.provider.seen();
        let verifier = seen.form("code_verifier").expect("a verifier was sent");
        assert!(verifier.len() >= 43 && verifier.len() <= 128);
        assert!(verifier
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'));
        assert_eq!(code_challenge(&verifier), seen.asked("code_challenge"));
        assert_ne!(verifier, seen.asked("code_challenge"));
    }

    #[test]
    fn pkce_the_fake_token_endpoint_rejects_a_wrong_verifier() {
        let provider = FakeProvider::start(Behaviour::default());
        let agent = http_agent("").unwrap();
        let redirect = REDIRECT.to_owned();
        let verifier = random_text().unwrap();
        let address = sign_in_address(
            &format!("{}/authorize", provider.issuer),
            &[
                ("response_type", "code"),
                ("client_id", CLIENT),
                ("redirect_uri", &redirect),
                ("state", "state-1"),
                ("nonce", "nonce-1"),
                ("code_challenge", &code_challenge(&verifier)),
                ("code_challenge_method", "S256"),
            ],
        );
        // Redirects are not followed by this agent: the answer is the 302 itself.
        assert_eq!(agent.get(&address).call().unwrap().status(), 302);

        let token_endpoint = format!("{}/token", provider.issuer);
        let form = |verifier: &'static str| {
            [
                ("grant_type", "authorization_code"),
                ("code", GOOD_CODE),
                ("redirect_uri", ""),
                ("client_id", CLIENT),
                ("code_verifier", verifier),
            ]
        };
        let mut wrong = form("wrong-verifier-wrong-verifier-wrong-verifier-1");
        wrong[2].1 = &redirect;
        let refused = exchange_code(&agent, &token_endpoint, &wrong, "").unwrap_err();
        assert!(
            refused.contains("PKCE verifier does not match"),
            "{refused}"
        );

        let mut right = form("");
        right[2].1 = &redirect;
        right[4].1 = &verifier;
        let id_token = exchange_code(&agent, &token_endpoint, &right, "").unwrap();
        assert_eq!(id_token.split('.').count(), 3);
    }

    #[test]
    fn client_secret_is_sent_when_there_is_one() {
        let outcome = run_with(Behaviour::default(), |config| {
            config.client_secret = "s3cr3t-value".to_owned();
        });
        assert!(outcome.result.is_ok());
        assert_eq!(
            outcome.provider.seen().form("client_secret").as_deref(),
            Some("s3cr3t-value")
        );
    }

    #[test]
    fn issuer_with_a_trailing_slash_works() {
        let outcome = run_with(Behaviour::default(), |config| {
            config.issuer = format!("  {}/ ", config.issuer);
            config.client_id = format!(" {CLIENT} ");
        });
        let identity = outcome.result.unwrap();
        assert_eq!(identity.issuer, outcome.provider.issuer);
        assert_eq!(identity.subject, "user-42");
    }

    #[test]
    fn provider_that_names_itself_with_a_trailing_slash_works() {
        let outcome = run(Behaviour {
            slash: true,
            ..Behaviour::default()
        });
        let identity = outcome.result.unwrap();
        assert_eq!(identity.issuer, outcome.provider.issuer);
        assert!(!identity.issuer.ends_with('/'));
    }

    #[test]
    fn padded_token_payload_is_read() {
        // Three lengths in a row: at least two of the payloads end in `=`.
        let padded = |subject: &str| make_token(&json!({"sub": subject}), true).contains('=');
        assert!(
            ["u", "us", "use"]
                .into_iter()
                .filter(|subject| padded(subject))
                .count()
                >= 2
        );
        for subject in ["u", "us", "use"] {
            let outcome = run(Behaviour {
                claims: vec![("sub", json!(subject))],
                padded: true,
                ..Behaviour::default()
            });
            assert_eq!(
                outcome.result.map(|identity| identity.subject),
                Ok(subject.to_owned())
            );
        }
    }

    #[test]
    fn wrong_nonce_in_the_token_is_refused() {
        let outcome = run(claim("nonce", json!("the-nonce-of-someone-else")));
        let problem = outcome.result.unwrap_err();
        assert!(
            problem.contains("does not belong to this sign-in"),
            "{problem}"
        );
        assert_eq!(outcome.provider.seen().token_calls, 1);
    }

    #[test]
    fn missing_nonce_in_the_token_is_refused() {
        let outcome = run(claim("nonce", Value::Null));
        assert!(outcome
            .result
            .unwrap_err()
            .contains("does not belong to this sign-in"));
    }

    #[test]
    fn wrong_audience_is_refused() {
        let outcome = run(claim("aud", json!("another-app")));
        let problem = outcome.result.unwrap_err();
        assert!(problem.contains("made for another app"), "{problem}");

        let outcome = run(claim("aud", json!(["another-app", "a-third-app"])));
        assert!(outcome.result.unwrap_err().contains("made for another app"));
    }

    #[test]
    fn audience_list_with_the_client_is_accepted() {
        let outcome = run(claim("aud", json!(["another-app", CLIENT])));
        assert!(outcome.result.is_ok());
    }

    #[test]
    fn expired_token_is_refused() {
        let outcome = run(claim("exp", json!(seconds_now() - 3600)));
        let problem = outcome.result.unwrap_err();
        assert!(problem.contains("no longer valid"), "{problem}");
    }

    #[test]
    fn issuer_in_the_token_must_be_the_configured_one() {
        let outcome = run(claim("iss", json!("https://login.elsewhere.example")));
        let problem = outcome.result.unwrap_err();
        assert!(problem.contains("another sign-in provider"), "{problem}");
    }

    #[test]
    fn empty_subject_is_refused() {
        let outcome = run(claim("sub", json!("")));
        assert!(outcome
            .result
            .unwrap_err()
            .contains("does not say who you are"));
    }

    #[test]
    fn state_mismatch_on_the_callback_is_refused() {
        let outcome = run(Behaviour {
            callback_state: Some("a-state-from-somewhere-else"),
            ..Behaviour::default()
        });
        let problem = outcome.result.unwrap_err();
        assert!(
            problem.contains("does not belong to this sign-in"),
            "{problem}"
        );
        assert_eq!(
            outcome.provider.seen().token_calls,
            0,
            "the code is not exchanged"
        );
    }

    #[test]
    fn access_denied_on_the_callback_is_reported() {
        let outcome = run(Behaviour {
            callback_error: Some(("access_denied", Some("The person said <no> & left"))),
            ..Behaviour::default()
        });
        let problem = outcome.result.unwrap_err();
        assert_eq!(
            problem,
            "The sign-in provider did not sign you in: The person said <no> & left."
        );
        assert_eq!(outcome.provider.seen().token_calls, 0);
    }

    #[test]
    fn access_denied_without_description_names_the_error() {
        let outcome = run(Behaviour {
            callback_error: Some(("access_denied", None)),
            ..Behaviour::default()
        });
        assert_eq!(
            outcome.result.unwrap_err(),
            "The sign-in provider did not sign you in (access_denied)."
        );
    }

    #[test]
    fn token_endpoint_error_carries_the_description() {
        let body = json!({
            "error": "invalid_client",
            "error_description": "Client authentication failed\nfor s3cr3t-value",
        });
        let outcome = run_with(
            Behaviour {
                token_answer: Some((400, body.to_string())),
                ..Behaviour::default()
            },
            |config| config.client_secret = "s3cr3t-value".to_owned(),
        );
        let problem = outcome.result.unwrap_err();
        assert_eq!(
            problem,
            "The sign-in provider refused the sign-in: Client authentication failed for ***."
        );
        assert!(!problem.contains("s3cr3t-value"));
    }

    #[test]
    fn token_endpoint_error_without_description_names_the_error() {
        let outcome = run(Behaviour {
            token_answer: Some((401, json!({"error": "invalid_client"}).to_string())),
            ..Behaviour::default()
        });
        assert_eq!(
            outcome.result.unwrap_err(),
            "The sign-in provider refused the sign-in: invalid_client."
        );

        let outcome = run(Behaviour {
            token_answer: Some((503, "<html>down</html>".to_owned())),
            ..Behaviour::default()
        });
        assert_eq!(
            outcome.result.unwrap_err(),
            "The sign-in provider refused the sign-in (answer 503)."
        );
    }

    #[test]
    fn token_answer_without_id_token_is_refused() {
        let outcome = run(Behaviour {
            token_answer: Some((200, json!({"access_token": "access-abc"}).to_string())),
            ..Behaviour::default()
        });
        let problem = outcome.result.unwrap_err();
        assert!(problem.contains("did not send an identity"), "{problem}");
        assert!(!problem.contains("access-abc"));
    }

    #[test]
    fn discovery_with_another_issuer_is_refused() {
        let outcome = run(Behaviour {
            discovery: vec![("issuer", json!("https://login.elsewhere.example"))],
            ..Behaviour::default()
        });
        let problem = outcome.result.unwrap_err();
        assert!(problem.contains("names itself differently"), "{problem}");
        assert!(!outcome.visited, "the browser is not sent on");
    }

    #[test]
    fn discovery_with_an_unsafe_endpoint_is_refused() {
        for name in ["authorization_endpoint", "token_endpoint"] {
            let outcome = run(Behaviour {
                discovery: vec![(name, json!("http://login.example.com/somewhere"))],
                ..Behaviour::default()
            });
            let problem = outcome.result.unwrap_err();
            assert!(problem.contains("not safe"), "{problem}");
            assert!(!outcome.visited, "the browser is not sent on");
        }
    }

    #[test]
    fn discovery_that_is_missing_is_reported() {
        // Nothing answers the discovery address: the fake provider says 404 for unknown paths.
        let provider = FakeProvider::start(Behaviour::default());
        let config = Config {
            issuer: format!("{}/no-such-realm", provider.issuer),
            client_id: CLIENT.to_owned(),
            client_secret: String::new(),
            ca_file: String::new(),
        };
        assert!(sign_in(&config).0.unwrap_err().contains("did not answer as expected"));

        // Nothing listens at all.
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let config = Config { issuer: format!("http://127.0.0.1:{free}"), ..config };
        assert!(sign_in(&config)
            .0
            .unwrap_err()
            .contains("could not reach the sign-in provider"));
    }

    #[test]
    fn missing_settings_are_reported_before_anything_else() {
        assert!(sign_in(&Config::default()).0.unwrap_err().contains("Enter the address"));
        let config = Config {
            issuer: "https://login.example.com".to_owned(),
            ..Config::default()
        };
        assert!(sign_in(&config).0.unwrap_err().contains("client ID"));
        let config = Config {
            issuer: "http://login.example.com".to_owned(),
            ..Config::default()
        };
        assert!(sign_in(&config).0.unwrap_err().contains("must start with https://"));
    }

    // ----- the parts -----

    #[test]
    fn check_issuer_accepts_https_and_loopback_http() {
        for issuer in [
            "https://login.example.com",
            "https://login.example.com/",
            "https://login.example.com:8443/realms/main",
            "HTTPS://Login.Example.com",
            "https://127.0.0.1",
            "https://[2001:db8::1]:8443",
            "http://127.0.0.1",
            "http://127.0.0.1:8080",
            "http://127.0.0.1:8080/realms/main/",
            "http://localhost:8080",
            "http://LOCALHOST",
            "http://[::1]",
            "http://[::1]:8080/realms/main",
            "  https://login.example.com  ",
        ] {
            assert_eq!(check_issuer(issuer), Ok(()), "{issuer}");
        }
    }

    #[test]
    fn check_issuer_refuses_other_http_and_tricks() {
        for issuer in [
            "http://login.example.com",
            "http://192.168.1.10:8080",
            "http://127.0.0.2",
            "http://localhost.example.com",
            "http://127.0.0.1.example.com",
            "http://[::2]",
            "http://[2001:db8::1]",
            "http://0.0.0.0",
        ] {
            let problem = check_issuer(issuer).unwrap_err();
            assert!(
                problem.contains("only works for a provider on the same machine as Fileflop"),
                "{issuer}"
            );
        }
        for issuer in [
            "http://127.0.0.1@example.com",
            "http://127.0.0.1:80@example.com",
            "http://127.0.0.1\\@example.com",
            "http://127.0.0.1\\.example.com",
            "http://localhost#@example.com",
            "http://127.0.0.1%2eexample.com",
            "http://127.0.0.1:99999",
            "http://127.0.0.1:",
            "http://127.0.0.1:+80",
            "http://[::1",
            "http://[::1]x",
            "http://",
            "https://",
            "https:///path",
            "https://login.example.com?x=1",
            "https://login.example.com/#part",
            "https://login example.com",
            "https://login.\texample.com",
            "https://user:password@login.example.com",
        ] {
            let problem = check_issuer(issuer).unwrap_err();
            assert!(
                problem.contains("not a valid web address"),
                "{issuer}: {problem}"
            );
        }
        for issuer in [
            "ftp://127.0.0.1",
            "login.example.com",
            "//login.example.com",
            "file:///etc",
        ] {
            let problem = check_issuer(issuer).unwrap_err();
            assert!(problem.contains("must start with https://"), "{issuer}");
        }
        assert!(check_issuer("").unwrap_err().contains("Enter the address"));
        assert!(check_issuer("   ")
            .unwrap_err()
            .contains("Enter the address"));
    }

    #[test]
    fn endpoints_may_carry_a_query_but_issuers_may_not() {
        assert!(inspect_address("https://login.example.com/authorize?tenant=a", true).is_ok());
        assert!(inspect_address("https://login.example.com/authorize?tenant=a", false).is_err());
        assert!(inspect_address("http://login.example.com/authorize", true).is_err());
        assert!(inspect_address("http://127.0.0.1@example.com/authorize", true).is_err());
    }

    #[test]
    fn config_reads_partial_settings() {
        let config: Config =
            serde_json::from_str(r#"{"issuer": "https://login.example.com"}"#).unwrap();
        assert_eq!(config.issuer, "https://login.example.com");
        assert_eq!(config.client_id, "");
    }

    #[test]
    fn code_challenge_matches_the_example_of_the_standard() {
        // RFC 7636, appendix B.
        assert_eq!(
            code_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn random_texts_are_long_and_different() {
        let first = random_text().unwrap();
        let second = random_text().unwrap();
        assert_eq!(first.len(), 43);
        assert_ne!(first, second);
        assert_eq!(URL_SAFE_NO_PAD.decode(&first).unwrap().len(), 32);
    }

    #[test]
    fn sign_in_address_is_percent_encoded() {
        let address = sign_in_address(
            "https://login.example.com/authorize",
            &[
                ("scope", "openid profile email"),
                ("redirect_uri", "http://127.0.0.1:8491/callback"),
            ],
        );
        assert_eq!(
            address,
            "https://login.example.com/authorize?scope=openid%20profile%20email\
             &redirect_uri=http%3A%2F%2F127.0.0.1%3A8491%2Fcallback"
        );
        let address = sign_in_address(
            "https://login.example.com/authorize?tenant=a",
            &[("state", "a&b=c é")],
        );
        assert_eq!(
            address,
            "https://login.example.com/authorize?tenant=a&state=a%26b%3Dc%20%C3%A9"
        );
    }

    #[test]
    fn queries_are_decoded() {
        let pairs = parse_query("code=a%2Fb+c&state=%C3%A9%zz&empty=&flag&&code=second");
        assert_eq!(parameter(&pairs, "code"), Some("a/b c"));
        assert_eq!(parameter(&pairs, "state"), Some("é%zz"));
        assert_eq!(parameter(&pairs, "empty"), Some(""));
        assert_eq!(parameter(&pairs, "flag"), Some(""));
        assert_eq!(parameter(&pairs, "missing"), None);
        let text = "a b&c=d/é?~";
        assert_eq!(percent_decode(&percent_encode(text)), text);
    }

    #[test]
    fn callback_is_read() {
        let query = |text: &str| parse_query(text);
        assert_eq!(
            read_callback(&query("code=abc&state=s1"), "s1", false),
            Ok("abc".to_owned())
        );
        assert!(read_callback(&query("code=abc&state=s2"), "s1", false).is_err());
        assert!(read_callback(&query("code=abc"), "s1", false).is_err());
        assert!(read_callback(&query(""), "s1", false).is_err());
        assert!(read_callback(&query("state=s1"), "s1", false)
            .unwrap_err()
            .contains("sign-in code"));
        assert!(read_callback(&query("code=&state=s1"), "s1", false).is_err());
        let long = format!("error=server_error&error_description={}", "x".repeat(5000));
        let problem = read_callback(&query(&long), "s1", false).unwrap_err();
        assert!(problem.chars().count() < 300, "a long text is cut");
        let lines = read_callback(&query("error=e&error_description=a%0D%0Ab%00c"), "s1", false);
        assert_eq!(
            lines.unwrap_err(),
            "The sign-in provider did not sign you in: a b c."
        );
    }

    #[test]
    fn the_username_is_read_from_its_claim() {
        let read = |claim: &str, more: &[(&str, Value)]| {
            let mut claims = json!({"iss": "https://login.example.org", "aud": CLIENT, "sub": "s", "exp": 2_000_000_000u64, "nonce": "n-1", "name": "Alice Example", "preferred_username": "alice", "email": "alice@example.com"});
            for (k, v) in more {
                claims[*k] = v.clone();
            }
            identity_from_token(&make_token(&claims, false), "https://login.example.org", CLIENT, "n-1", 1_900_000_000, "", claim).unwrap().username
        };
        assert_eq!(read(USERNAME_CLAIM, &[]).as_deref(), Some("alice"));
        assert_eq!(read("upn", &[]), None, "missing: nobody on the list");
        assert_eq!(read("upn", &[("upn", json!(["alice"]))]), None, "only text");
        assert_eq!(read("email", &[]).as_deref(), Some("alice@example.com"));
        assert_eq!(read("email", &[("email_verified", json!(false))]), None, "an address nobody checked names nobody");
        assert_eq!(read("email", &[("email_verified", json!("false"))]), None, "written as text too");
        // The same for the claim accounts are linked by.
        let claims = json!({"iss": "https://login.example.org", "aud": CLIENT, "sub": "s", "exp": 2_000_000_000u64, "nonce": "n-1", "email": "alice@example.com", "email_verified": false});
        let who = identity_from_token(&make_token(&claims, false), "https://login.example.org", CLIENT, "n-1", 1_900_000_000, "email", "sub").unwrap();
        assert!(who.join_value.is_none() && who.email_unchecked);
    }

    #[test]
    fn the_join_claim_is_read_only_as_plain_text() {
        const ISSUER: &str = "https://login.example.com";
        const NOW: u64 = 1_800_000_000;
        let read = |claim: &str, changes: &[(&'static str, Value)]| {
            let mut claims = json!({ "iss": ISSUER, "aud": CLIENT, "sub": "user-42", "exp": NOW + 300, "nonce": "n-1" });
            replace(&mut claims, changes);
            identity_from_token(&make_token(&claims, false), ISSUER, CLIENT, "n-1", NOW, claim, "").unwrap().join_value
        };
        assert_eq!(read("preferred_username", &[("preferred_username", json!(" alice "))]), Some("alice".to_owned()));
        assert_eq!(read("upn", &[("upn", json!("alice@example.com"))]), Some("alice@example.com".to_owned()));
        assert_eq!(read("", &[("preferred_username", json!("alice"))]), None, "not asked for: the join is off");
        assert_eq!(read("preferred_username", &[]), None, "missing");
        for odd in [json!(""), json!("   "), json!(42), json!(["alice"]), json!({"v": "alice"}), json!(null), json!(true), json!("a\nb"), json!("x".repeat(300))] {
            assert_eq!(read("preferred_username", &[("preferred_username", odd.clone())]), None, "{odd}");
        }
    }

    #[test]
    fn claims_are_checked() {
        const ISSUER: &str = "https://login.example.com";
        const NOW: u64 = 1_800_000_000;
        let token = |changes: &[(&'static str, Value)]| {
            let mut claims = json!({
                "iss": ISSUER, "aud": CLIENT, "sub": "user-42", "exp": NOW + 300, "nonce": "n-1",
            });
            replace(&mut claims, changes);
            make_token(&claims, false)
        };
        let read = |changes: &[(&'static str, Value)]| {
            identity_from_token(&token(changes), ISSUER, CLIENT, "n-1", NOW, "", "")
        };

        // Name: the first of name, preferred_username, email that is not empty; else the subject.
        let identity = read(&[]).unwrap();
        assert_eq!(
            (identity.name.as_str(), identity.email.as_str()),
            ("user-42", "")
        );
        assert_eq!(identity.issuer, ISSUER);
        let identity = read(&[("email", json!("alice@example.com"))]).unwrap();
        assert_eq!(
            (identity.name.as_str(), identity.email.as_str()),
            ("alice@example.com", "alice@example.com")
        );
        let identity = read(&[
            ("email", json!("alice@example.com")),
            ("preferred_username", json!("ada")),
        ])
        .unwrap();
        assert_eq!(identity.name, "ada");
        let identity = read(&[
            ("email", json!("alice@example.com")),
            ("preferred_username", json!("ada")),
            ("name", json!("Alice Example")),
        ])
        .unwrap();
        assert_eq!(identity.name, "Alice Example");
        let identity =
            read(&[("name", json!("  ")), ("preferred_username", json!("ada"))]).unwrap();
        assert_eq!(identity.name, "ada");
        let identity = read(&[("name", json!(17)), ("email", json!(false))]).unwrap();
        assert_eq!(
            (identity.name.as_str(), identity.email.as_str()),
            ("user-42", "")
        );

        // The issuer, ignoring one trailing slash.
        assert!(read(&[("iss", json!(format!("{ISSUER}/")))]).is_ok());
        assert!(read(&[("iss", json!(format!("{ISSUER}//")))]).is_err());
        assert!(read(&[("iss", json!("https://login.example.org"))]).is_err());
        assert!(read(&[("iss", Value::Null)]).is_err());

        // The audience.
        assert!(read(&[("aud", json!([CLIENT]))]).is_ok());
        assert!(read(&[("aud", json!([]))]).is_err());
        assert!(read(&[("aud", json!(format!("{CLIENT}-2")))]).is_err());
        assert!(read(&[("aud", Value::Null)]).is_err());

        // The time, with 60 seconds of clock difference.
        assert!(read(&[("exp", json!(NOW + 1))]).is_ok());
        assert!(read(&[("exp", json!(NOW - 30))]).is_ok());
        assert!(read(&[("exp", json!(NOW as f64 - 30.5))]).is_ok());
        assert!(read(&[("exp", json!(NOW - 60))]).is_err());
        assert!(read(&[("exp", json!(NOW - 3600))]).is_err());
        assert!(read(&[("exp", json!("tomorrow"))]).is_err());
        assert!(read(&[("exp", Value::Null)]).is_err());

        // The nonce and the subject.
        assert!(read(&[("nonce", json!("n-2"))]).is_err());
        assert!(read(&[("nonce", Value::Null)]).is_err());
        assert!(read(&[("sub", json!(""))]).is_err());
        assert!(read(&[("sub", json!(42))]).is_err());
        assert!(read(&[("sub", Value::Null)]).is_err());

        // Not a token at all.
        for broken in [
            "", "abc", "a.b", "a.b.c.d", "a.!!!.c", "a.e30.c", "a.WzFd.c",
        ] {
            let problem = identity_from_token(broken, ISSUER, CLIENT, "n-1", NOW, "", "").unwrap_err();
            assert!(!problem.is_empty(), "{broken}");
        }
        assert_eq!(
            identity_from_token("a.WzFd.c", ISSUER, CLIENT, "n-1", NOW, "", "").unwrap_err(),
            UNREADABLE_IDENTITY
        );
    }

    #[test]
    fn messages_are_plain_sentences() {
        let outcomes = [
            run(claim("nonce", json!("x"))).result,
            run(claim("aud", json!("x"))).result,
            run(claim("exp", json!(1))).result,
            run(claim("iss", json!("x"))).result,
            run(Behaviour {
                token_answer: Some((200, "not json".to_owned())),
                ..Behaviour::default()
            })
            .result,
            run(Behaviour {
                token_answer: Some((200, json!({"id_token": "x.y"}).to_string())),
                ..Behaviour::default()
            })
            .result,
        ];
        for outcome in outcomes {
            let problem = outcome.unwrap_err();
            assert!(problem.ends_with('.'), "{problem}");
            assert!(problem.chars().next().unwrap().is_uppercase(), "{problem}");
            for technical in [
                "Err(",
                "Some(",
                "{",
                "}",
                "ureq",
                "serde",
                "eyJ",
                "Transport",
                "::",
            ] {
                assert!(!problem.contains(technical), "{problem}");
            }
        }
    }
}
