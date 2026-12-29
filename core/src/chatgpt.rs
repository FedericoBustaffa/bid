//! "Sign in with ChatGPT", which lets requests count against a ChatGPT plan instead of an
//! API key. This is OpenAI's flow for open-source and locally run apps:
//! <https://developers.openai.com/siwc/token-sharing-open-source/sign-in>

use base64::{engine::general_purpose::URL_SAFE_NO_PAD as BASE64, Engine};
use ring::{
    digest,
    rand::{SecureRandom, SystemRandom},
    signature::{RsaPublicKeyComponents, RSA_PKCS1_2048_8192_SHA256},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

pub const AUTH: &str = "https://auth.openai.com";
/// The name the person sees when approving, and in ChatGPT's settings.
const NAME: &str = "Break It Down";
const REGISTER: &str = "dynamic_agent_client";
const RESOURCE: &str = "https://api.openai.com/v1";
const PLAN: &str = "chatgpt.tokens.use.direct";
const SCOPES: &str = "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";
/// How long the browser has to come back.
const PATIENCE: Duration = Duration::from_secs(300);

/// What is kept between runs. It is small, since some keyrings take little.
#[derive(Clone, Serialize, Deserialize)]
pub struct Account {
    /// Issued to this computer at the first sign-in, and used again afterwards.
    pub client_id: String,
    pub email: String,
    /// None once signed out.
    pub refresh_token: Option<String>,
}

/// Good for an hour. Kept in memory only.
pub struct Access {
    pub token: String,
    until: Instant,
}

impl Access {
    pub fn fresh(&self) -> bool {
        self.until > Instant::now() + Duration::from_secs(60)
    }
}

#[derive(Deserialize)]
struct Tokens {
    access_token: String,
    refresh_token: Option<String>,
    id_token: Option<String>,
    expires_in: u64,
    #[serde(default)]
    scope: Option<String>,
}

impl Tokens {
    fn access(&self) -> Access {
        Access { token: self.access_token.clone(), until: Instant::now() + Duration::from_secs(self.expires_in) }
    }
}

#[derive(Debug)]
pub enum RefreshError {
    /// The sign-in is over, and only a new one helps.
    Ended,
    Other(String),
}

fn random() -> Result<String, String> {
    let mut bytes = [0; 32];
    SystemRandom::new().fill(&mut bytes).map_err(|_| "No random numbers from the system")?;
    Ok(BASE64.encode(bytes))
}

fn challenge(verifier: &str) -> String {
    BASE64.encode(digest::digest(&digest::SHA256, verifier.as_bytes()))
}

fn http() -> Result<reqwest::Client, String> {
    reqwest::Client::builder().timeout(Duration::from_secs(30)).build().map_err(|e| e.to_string())
}

fn unreachable(e: reqwest::Error) -> String {
    format!("Can't reach OpenAI to sign in: {}", e.without_url())
}

/// The token endpoint's answer, or its error code.
async fn token(auth: &str, form: &[(&str, &str)]) -> Result<Tokens, (String, String)> {
    let other = |e: String| (String::new(), e);
    let response = http().map_err(other)?.post(format!("{auth}/api/accounts/oauth/token")).form(form).send().await.map_err(|e| other(unreachable(e)))?;
    let status = response.status().as_u16();
    let body: Value = response.json().await.unwrap_or_default();
    if status != 200 {
        let error = &body["error"];
        let code = error.as_str().or(error["code"].as_str()).unwrap_or_default().to_string();
        let detail = body["error_description"].as_str().or(error["message"].as_str()).unwrap_or(&code);
        return Err((code.clone(), format!("OpenAI refused the sign-in ({status} {detail})")));
    }
    serde_json::from_value(body).map_err(|_| other("OpenAI's answer to the sign-in can't be read".into()))
}

/// Signs in through the browser, which `open` shows. `known` is the account that signed in
/// before on this computer, `host` names the computer.
pub async fn sign_in(
    auth: &str,
    host: &str,
    known: Option<&Account>,
    open: impl FnOnce(&str) -> Result<(), String>,
) -> Result<(Account, Access), String> {
    let listener = TcpListener::bind("127.0.0.1:0").await.map_err(|e| format!("Can't wait for the browser: {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let redirect = format!("http://127.0.0.1:{port}/auth/callback");
    let (state, nonce, verifier) = (random()?, random()?, random()?);
    let code_challenge = challenge(&verifier);
    let mut query = vec![
        ("client_id", known.map_or(REGISTER, |a| &a.client_id)),
        ("ext_agent_host_id", host),
        ("response_type", "code"),
        ("redirect_uri", &redirect),
        ("scope", SCOPES),
        ("resource", RESOURCE),
        ("state", &state),
        ("nonce", &nonce),
        ("code_challenge_method", "S256"),
        ("code_challenge", &code_challenge),
    ];
    match known {
        Some(account) => query.push(("login_hint", &account.email)),
        None => query.push(("agent_name_hint", NAME)),
    }
    let address = reqwest::Url::parse_with_params(&format!("{auth}/api/accounts/authorize"), &query).map_err(|e| e.to_string())?;
    open(address.as_str())?;

    let (code, issued) = tokio::time::timeout(PATIENCE, callback(listener, &state)).await.map_err(|_| "The sign-in in the browser took too long")??;
    let client_id = match (known, issued) {
        (Some(account), Some(issued)) if issued != account.client_id => return Err("OpenAI answered for another registration".into()),
        (Some(account), _) => account.client_id.clone(),
        (None, Some(issued)) if issued != REGISTER => issued,
        (None, _) => return Err("OpenAI did not finish registering the app".into()),
    };
    let tokens = token(auth, &[
        ("grant_type", "authorization_code"),
        ("client_id", &client_id),
        ("code", &code),
        ("code_verifier", &verifier),
        ("redirect_uri", &redirect),
        ("resource", RESOURCE),
    ])
    .await
    .map_err(|(_, message)| message)?;

    let keys: Value = http()?.get(format!("{auth}/.well-known/jwks.json")).send().await.map_err(unreachable)?.json().await.map_err(unreachable)?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let id_token = tokens.id_token.as_deref().ok_or("OpenAI did not say who signed in")?;
    let email = identity(id_token, &keys, &client_id, &nonce, now)?;
    if !tokens.scope.as_deref().unwrap_or_default().split(' ').any(|s| s == PLAN) {
        return Err("Using your ChatGPT plan was not allowed. Sign in again and allow it.".into());
    }
    let refresh_token = Some(tokens.refresh_token.clone().ok_or("OpenAI gave no way to stay signed in")?);
    Ok((Account { client_id, email, refresh_token }, tokens.access()))
}

/// Waits for the browser to come back with a code.
async fn callback(listener: TcpListener, state: &str) -> Result<(String, Option<String>), String> {
    loop {
        let (mut stream, _) = listener.accept().await.map_err(|e| e.to_string())?;
        let mut request = Vec::new();
        let mut buffer = [0; 2048];
        // Only the first line matters. A connection that says nothing must not hold up the next.
        let read = tokio::time::timeout(Duration::from_secs(5), async {
            while !request.contains(&b'\n') && request.len() < 16_384 {
                match stream.read(&mut buffer).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => request.extend_from_slice(&buffer[..n]),
                }
            }
        });
        if read.await.is_err() {
            continue;
        }
        let line = String::from_utf8_lossy(&request);
        let target = line.split_whitespace().nth(1).unwrap_or_default();
        let url = reqwest::Url::parse(&format!("http://127.0.0.1{target}")).ok().filter(|u| u.path() == "/auth/callback");
        let value = |name: &str| url.as_ref()?.query_pairs().find(|(k, _)| k == name).map(|(_, v)| v.into_owned());
        // Anything else on this computer may knock here; without the right state it is ignored.
        let outcome = (value("state").as_deref() == Some(state)).then(|| match (value("error"), value("code")) {
            (Some(error), _) if error == "access_denied" => Err("The sign-in was declined".to_string()),
            (Some(error), _) => Err(format!("OpenAI refused the sign-in ({error})")),
            (None, Some(code)) => Ok((code, value("client_id"))),
            (None, None) => Err("The browser came back without a code".to_string()),
        });
        let (status, message) = match &outcome {
            None => ("404 Not Found", "Nothing here."),
            Some(Ok(_)) => ("200 OK", "Signed in. You can close this page and go back to Break It Down."),
            Some(Err(_)) => ("200 OK", "The sign-in did not work. Go back to Break It Down to see why."),
        };
        let page = format!("<!doctype html><meta charset=utf-8><title>Break It Down</title><p style=\"font:18px system-ui;margin:3em\">{message}</p>");
        let answer = format!("HTTP/1.1 {status}\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{page}", page.len());
        let _ = stream.write_all(answer.as_bytes()).await;
        let _ = stream.shutdown().await;
        if let Some(outcome) = outcome {
            return outcome;
        }
    }
}

/// Checks that OpenAI signed the ID token for this attempt, and returns the email in it.
fn identity(token: &str, keys: &Value, client_id: &str, nonce: &str, now: u64) -> Result<String, String> {
    let wrong = || "OpenAI's proof of who signed in doesn't check out".to_string();
    let (signed, signature) = token.rsplit_once('.').ok_or_else(wrong)?;
    let (header, claims) = signed.split_once('.').ok_or_else(wrong)?;
    let decode = |part: &str| BASE64.decode(part).map_err(|_| wrong());
    let json = |part: &str| serde_json::from_slice::<Value>(&decode(part)?).map_err(|_| wrong());
    let header = json(header)?;
    if header["alg"] != "RS256" {
        return Err(wrong());
    }
    let key = keys["keys"].as_array().into_iter().flatten().find(|k| k["kid"] == header["kid"] && k["kty"] == "RSA").ok_or_else(wrong)?;
    let number = |name: &str| decode(key[name].as_str().unwrap_or_default());
    RsaPublicKeyComponents { n: number("n")?, e: number("e")? }
        .verify(&RSA_PKCS1_2048_8192_SHA256, signed.as_bytes(), &decode(signature)?)
        .map_err(|_| wrong())?;
    let claims = json(claims)?;
    let ours = claims["aud"] == client_id || claims["aud"].as_array().is_some_and(|all| all.iter().any(|a| a == client_id));
    if claims["iss"] != AUTH || !ours || claims["nonce"] != nonce || claims["exp"].as_u64().is_none_or(|exp| exp <= now) {
        return Err(wrong());
    }
    Ok(claims["email"].as_str().unwrap_or_default().into())
}

/// A new access token. The refresh token changes each time, so `account` must be saved.
pub async fn refresh(auth: &str, account: &mut Account) -> Result<Access, RefreshError> {
    let old = account.refresh_token.as_deref().ok_or(RefreshError::Ended)?;
    let tokens = token(auth, &[("grant_type", "refresh_token"), ("client_id", &account.client_id), ("refresh_token", old), ("resource", RESOURCE)])
        .await
        .map_err(|(code, message)| match code.as_str() {
            "invalid_grant" | "invalid_refresh_token" | "token_expired" | "refresh_token_expired" | "refresh_token_invalidated" | "refresh_token_reused" => RefreshError::Ended,
            _ => RefreshError::Other(message),
        })?;
    let access = tokens.access();
    if tokens.refresh_token.is_some() {
        account.refresh_token = tokens.refresh_token;
    }
    Ok(access)
}

/// Tells OpenAI to forget the sign-in.
pub async fn revoke(auth: &str, account: &Account) -> Result<(), String> {
    let Some(token) = &account.refresh_token else { return Ok(()) };
    let form = [("token", token.as_str()), ("token_type_hint", "refresh_token"), ("client_id", &account.client_id)];
    let response = http()?.post(format!("{auth}/api/accounts/oauth/revoke")).form(&form).send().await.map_err(unreachable)?;
    response.error_for_status().map(|_| ()).map_err(unreachable)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The example of RFC 7636, appendix B.
    #[test]
    fn the_challenge_is_as_the_standard_says() {
        assert_eq!(challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }

    /// Signed with a key made for this test.
    #[test]
    fn who_signed_in_is_believed_only_with_openais_signature() {
        let token = "eyJhbGciOiAiUlMyNTYiLCAia2lkIjogInRlc3QifQ.eyJpc3MiOiAiaHR0cHM6Ly9hdXRoLm9wZW5haS5jb20iLCAiYXVkIjogWyJvYWlhcHBfMSJdLCAibm9uY2UiOiAibiIsICJleHAiOiAxMDAsICJlbWFpbCI6ICJhQGIuYyJ9.DBxKSyJkWsuxYXVNoIRmuOA1fCp6sGw_DbmYvr4Cnd64oCs9bBRWgeQmPv4blGvKmqWypt2qQCNVjqwhQTwu9R8Saz_nUfzhMSMdOAHq2t7s_g7U_hmA0p86Js_hjS9WR50LhoHGjn_o2OqQQMdpGsL7CQHo2OZ7OzkbfX51s1lFntsyp8N-zbhIjmeb978WAdcQhmE5lT14z-NdH-m55xCsHC4vh1Z8ZV2pAaqFr8zv0-Ny9W-DJQ6pktIdru68Ul-PNiOUyVOj_xbFxTRBf9-Zzgdx1RXkJ-v3dvKYwt08BT8Q-SVdl4J5faTyDSiBii12I0uVmMN5sLVzWdZMsQ";
        let keys = serde_json::json!({ "keys": [{ "kid": "test", "kty": "RSA", "e": "AQAB", "n": "3_APfEdkNwtflSwc6Zghbc8xsrmNx6PzDfqmbHVhiEGrAiLnYy_0sF510W7NstuqQp3mMBBdY-q9AGBI0H4-E8aD8rMowRCcGZKvsYm6w7HIkS7vnHIicomcqHhlj0xz95i2J0HZLnBBRhr2cqiEM3B_1xebTsQLkJYejD4JlBbIjNpJdhqL0cvVOwzz1Y1k8fJ-gMc6qrBZLw3cdvNdn5ceEvqMnVxFgPHnTeaQlz6d6YnMhM1xsOGPU9gEtwLFbb6F4A3kFeVebLt10osGGwXKULGTr3WSg3GYKGnVoRA1Tj_gxiy01drdckFDfQIUyeytUy2f7WKzHRWKDN1chQ" }] });
        assert_eq!(identity(token, &keys, "oaiapp_1", "n", 99).unwrap(), "a@b.c");
        for (client, nonce, now) in [("oaiapp_2", "n", 99), ("oaiapp_1", "m", 99), ("oaiapp_1", "n", 100)] {
            assert!(identity(token, &keys, client, nonce, now).is_err());
        }
        let (rest, last) = token.split_at(token.len() - 10);
        let forged = format!("{rest}{}", if last.starts_with('A') { last.replacen('A', "B", 1) } else { format!("A{}", &last[1..]) });
        assert!(identity(&forged, &keys, "oaiapp_1", "n", 99).is_err());
    }

    #[tokio::test]
    async fn only_the_browser_of_this_attempt_is_heard() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let waiting = tokio::spawn(async move { callback(listener, "right").await });
        let visit = |query: &'static str| async move { reqwest::get(format!("http://{address}/auth/callback?{query}")).await.unwrap().status().as_u16() };
        assert_eq!(visit("state=wrong&code=stolen").await, 404);
        assert_eq!(visit("state=right&code=abc&client_id=oaiapp_1").await, 200);
        assert_eq!(waiting.await.unwrap().unwrap(), ("abc".into(), Some("oaiapp_1".into())));
    }
}
