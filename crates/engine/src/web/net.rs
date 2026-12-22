//! One HTTP request and an honest reading of the answer.

use crate::error::{Error, Result};
use crate::filename;
use base64::Engine as _;
use reqwest::{StatusCode, header as h};
use std::time::Duration;
use url::Url;

/// Headers that belong to the person's session. They go to the site they came
/// from and nowhere else: not to mirrors, not to redirect targets.
#[derive(Clone, Default, Debug)]
pub struct Session {
    pub headers: Vec<(String, String)>,
    pub user_agent: Option<String>,
}

#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
}

#[derive(Clone, Debug, Default)]
pub struct Meta {
    pub size: Option<u64>,
    pub ranges: bool,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub content_type: Option<String>,
    pub name: Option<String>,
    pub sha256: Option<String>,
    pub mirrors: Vec<String>,
    pub attachment: bool,
    /// The server packed the answer although it was asked not to.
    pub encoding: Option<String>,
}

pub struct Opened {
    pub url: Url,
    pub status: StatusCode,
    pub start: u64,
    pub meta: Meta,
    pub resp: reqwest::Response,
}

impl std::fmt::Debug for Opened {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Opened({} {})", self.status, self.url)
    }
}

/// Why one request did not work. The engine decides what to do about it.
#[derive(Debug, Clone)]
pub enum Trouble {
    /// No connection, or no answer.
    Network(String),
    /// Data was flowing and then stopped.
    Cut,
    /// "Slow down" (429, 503), with the wait the server asked for.
    Busy(Option<Duration>),
    /// 401, 403, 404, 410...: the link may have expired.
    Denied(u16),
    /// Other 5xx.
    Server(u16),
    Fatal(Error),
}

impl Trouble {
    pub fn into_error(self) -> Error {
        match self {
            Trouble::Network(s) => Error::Unreachable(s),
            Trouble::Cut => Error::Unreachable("the connection was cut".into()),
            Trouble::Busy(_) => Error::ServerTrouble(429),
            Trouble::Denied(401 | 407) => Error::LoginRequired,
            Trouble::Denied(404) => Error::NotFound,
            Trouble::Denied(410) => Error::LinkExpired,
            Trouble::Denied(c) => Error::Refused(c),
            Trouble::Server(c) => Error::ServerTrouble(c),
            Trouble::Fatal(e) => e,
        }
    }
}

/// Encryption for everybody who talks to the web.
pub(crate) fn ready() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
}

impl Client {
    pub fn new(connect_timeout: Duration) -> Result<Self> {
        ready();
        let http = reqwest::Client::builder()
            .http1_only()
            .redirect(reqwest::redirect::Policy::none()) // handled below
            .connect_timeout(connect_timeout)
            .tcp_nodelay(true)
            .tcp_keepalive(Duration::from_secs(30))
            .pool_max_idle_per_host(4)
            .pool_idle_timeout(Duration::from_secs(20))
            .build()
            .map_err(|e| Error::Unreachable(explain(&e)))?;
        Ok(Client { http })
    }

    /// POST a small JSON text, and read the whole small answer, whatever its number is.
    /// No redirects: what is sent belongs to this site only.
    pub async fn post(
        &self,
        url: &Url,
        session: &Session,
        body: String,
        wait: Duration,
        most: usize,
    ) -> Result<(u16, Vec<u8>)> {
        let late = || Error::Unreachable("the server did not answer in time".into());
        let mut r = self
            .http
            .post(url.clone())
            .header(h::ACCEPT, "application/json")
            .header(h::CONTENT_TYPE, "application/json")
            .body(body);
        if let Some(ua) = &session.user_agent {
            r = r.header(h::USER_AGENT, ua);
        }
        for (k, v) in &session.headers {
            r = r.header(k, v);
        }
        let lost = |e: reqwest::Error| Error::Unreachable(explain(&e));
        let r = tokio::time::timeout(wait, r.send()).await;
        let mut r = r.map_err(|_| late())?.map_err(lost)?;
        let mut all = vec![];
        while let Some(b) = tokio::time::timeout(wait, r.chunk())
            .await
            .map_err(|_| late())?
            .map_err(lost)?
        {
            all.extend_from_slice(&b);
            if all.len() > most {
                return Err(Error::BadServer("the answer is far too long".into()));
            }
        }
        Ok((r.status().as_u16(), all))
    }

    /// GET `url`, following redirects. `range` is [start, end) with an open end.
    pub async fn get(
        &self,
        url: &Url,
        session: Option<&Session>,
        range: Option<(u64, Option<u64>)>,
        if_range: Option<&str>,
        answer_timeout: Duration,
    ) -> std::result::Result<Opened, Trouble> {
        let home = origin(url);
        let mut at = url.clone();
        for _ in 0..12 {
            // "identity": a compressed answer would make byte positions meaningless.
            let mut r = self
                .http
                .get(at.clone())
                .header(h::ACCEPT_ENCODING, "identity");
            r = r.header(h::ACCEPT, "*/*");
            let ua = session.and_then(|s| s.user_agent.as_deref());
            r = r.header(
                h::USER_AGENT,
                ua.unwrap_or(concat!("Thrust/", env!("CARGO_PKG_VERSION"))),
            );
            if let Some(s) = session
                && origin(&at) == home
            {
                for (k, v) in &s.headers {
                    r = r.header(k, v);
                }
            }
            if let Some((a, b)) = range {
                let v = match b {
                    Some(b) => format!("bytes={a}-{}", b - 1),
                    None => format!("bytes={a}-"),
                };
                r = r.header(h::RANGE, v);
                if let Some(t) = if_range {
                    r = r.header(h::IF_RANGE, t);
                }
            }
            let resp = match tokio::time::timeout(answer_timeout, r.send()).await {
                Err(_) => return Err(Trouble::Network("the server did not answer in time".into())),
                Ok(Err(e)) if e.is_builder() => {
                    return Err(Trouble::Fatal(Error::InvalidUrl(explain(&e))));
                }
                Ok(Err(e)) => return Err(Trouble::Network(explain(&e))),
                Ok(Ok(r)) => r,
            };
            let st = resp.status();
            if matches!(st.as_u16(), 301 | 302 | 303 | 307 | 308) {
                if let Some(l) = text(&resp, h::LOCATION)
                    && crate::torrent::hash_of(&l).is_some()
                {
                    let near = !is_public(&at);
                    let l = if near {
                        l
                    } else {
                        crate::torrent::from_outside(&l)
                    };
                    return Err(Trouble::Fatal(Error::IsMagnet(l)));
                }
                let to = text(&resp, h::LOCATION)
                    .and_then(|l| at.join(&l).ok())
                    .filter(|u| matches!(u.scheme(), "http" | "https"))
                    .ok_or_else(|| Trouble::Fatal(Error::BadServer("broken redirect".into())))?;
                if is_public(&at) && !is_public(&to) {
                    // Nobody's download lives there, but routers and local
                    // programs do, and hotel sign-in pages.
                    return Err(Trouble::Fatal(Error::BadServer(
                        "the link leads to a private network address".into(),
                    )));
                }
                at = to;
                continue;
            }
            return read_answer(at, st, resp, range);
        }
        Err(Trouble::Fatal(Error::BadServer(
            "the link redirects in circles".into(),
        )))
    }
}

fn read_answer(
    url: Url,
    status: StatusCode,
    resp: reqwest::Response,
    range: Option<(u64, Option<u64>)>,
) -> std::result::Result<Opened, Trouble> {
    match status.as_u16() {
        200 | 206 => {}
        429 | 503 => return Err(Trouble::Busy(retry_after(&resp))),
        408 | 425 | 500..=599 => return Err(Trouble::Server(status.as_u16())),
        c => return Err(Trouble::Denied(c)),
    }
    let mut m = Meta {
        etag: text(&resp, h::ETAG),
        last_modified: text(&resp, h::LAST_MODIFIED),
        content_type: text(&resp, h::CONTENT_TYPE),
        encoding: text(&resp, h::CONTENT_ENCODING).filter(|e| !matches!(e.trim(), "" | "identity")),
        ..Default::default()
    };
    if let Some(cd) = text_lossy(&resp, h::CONTENT_DISPOSITION) {
        m.attachment = cd
            .trim_start()
            .to_ascii_lowercase()
            .starts_with("attachment");
        m.name = filename::from_content_disposition(&cd);
    }
    m.sha256 = published_sha256(&resp);
    m.mirrors = published_mirrors(&resp, &url);
    let mut start = 0;
    if status == StatusCode::PARTIAL_CONTENT {
        let (a, _b, total) = text(&resp, h::CONTENT_RANGE)
            .and_then(|v| content_range(&v))
            .ok_or_else(|| Trouble::Fatal(Error::BadServer("unclear byte range".into())))?;
        if range.is_none_or(|(want, _)| want != a) {
            return Err(Trouble::Fatal(Error::BadServer(
                "wrong part of the file".into(),
            )));
        }
        start = a;
        m.size = total;
        m.ranges = total.is_some();
    } else {
        m.size = text(&resp, h::CONTENT_LENGTH).and_then(|v| v.trim().parse().ok());
    }
    Ok(Opened {
        url,
        status,
        start,
        meta: m,
        resp,
    })
}

pub fn origin(u: &Url) -> String {
    u.origin().ascii_serialization()
}

fn text(r: &reqwest::Response, k: h::HeaderName) -> Option<String> {
    Some(r.headers().get(k)?.to_str().ok()?.to_string())
}

/// Some servers put raw UTF-8 (Arabic names, for example) in headers.
fn text_lossy(r: &reqwest::Response, k: h::HeaderName) -> Option<String> {
    Some(String::from_utf8_lossy(r.headers().get(k)?.as_bytes()).into_owned())
}

fn retry_after(r: &reqwest::Response) -> Option<Duration> {
    text(r, h::RETRY_AFTER)?
        .trim()
        .parse()
        .ok()
        .map(Duration::from_secs)
}

/// "bytes 0-99/1000" -> (0, 100, Some(1000))
pub fn content_range(v: &str) -> Option<(u64, u64, Option<u64>)> {
    let v = v.trim().strip_prefix("bytes")?.trim();
    let (r, total) = v.split_once('/')?;
    let (a, b) = r.trim().split_once('-')?;
    let (a, b): (u64, u64) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
    let total = match total.trim() {
        "*" => None,
        t => Some(t.parse().ok()?),
    };
    (a <= b && total.is_none_or(|t| b < t)).then_some((a, b + 1, total))
}

/// `Repr-Digest` (RFC 9530) or the older `Digest` (RFC 3230). Both describe the
/// whole file even when only a part was requested. `Content-Digest` does not.
fn published_sha256(r: &reqwest::Response) -> Option<String> {
    let all = |k: &str| -> String {
        let v: Vec<_> = r
            .headers()
            .get_all(k)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .collect();
        v.join(",")
    };
    parse_digest(&all("repr-digest")).or_else(|| parse_digest(&all("digest")))
}

fn parse_digest(v: &str) -> Option<String> {
    v.split(',').find_map(|p| {
        let (k, val) = p.trim().split_once('=')?;
        if !k.eq_ignore_ascii_case("sha-256") {
            return None;
        }
        let raw = base64::engine::general_purpose::STANDARD
            .decode(val.trim().trim_matches(':'))
            .ok()?;
        (raw.len() == 32).then(|| crate::storage::hex(&raw))
    })
}

/// `Link: <https://mirror/file>; rel=duplicate; pri=1` (RFC 6249).
fn published_mirrors(r: &reqwest::Response, base: &Url) -> Vec<String> {
    let mut found: Vec<(u32, String)> = Vec::new();
    for v in r.headers().get_all(h::LINK) {
        let Ok(v) = v.to_str() else { continue };
        for part in split_links(v) {
            let Some((target, rest)) = part.split_once('>') else {
                continue;
            };
            let p = filename::params(rest);
            let get = |k: &str| p.iter().find(|x| x.0 == k).map(|x| x.1.as_str());
            if !get("rel")
                .unwrap_or("")
                .split_whitespace()
                .any(|w| w.eq_ignore_ascii_case("duplicate"))
            {
                continue;
            }
            let Ok(u) = base.join(target.trim().trim_start_matches('<')) else {
                continue;
            };
            if acceptable_mirror(&u, base) {
                found.push((
                    get("pri").and_then(|p| p.parse().ok()).unwrap_or(999_999),
                    u.into(),
                ));
            }
        }
    }
    found.sort();
    found.dedup_by(|a, b| a.1 == b.1);
    found.into_iter().map(|x| x.1).take(8).collect()
}

fn split_links(v: &str) -> Vec<&str> {
    let (mut out, mut from, mut inside, mut quoted) = (vec![], 0, false, false);
    for (i, c) in v.char_indices() {
        match c {
            '<' if !quoted => inside = true,
            '>' if !quoted => inside = false,
            '"' if !inside => quoted = !quoted,
            ',' if !inside && !quoted => {
                out.push(&v[from..i]);
                from = i + 1;
            }
            _ => {}
        }
    }
    out.push(&v[from..]);
    out
}

/// A site may suggest mirrors, but not weaken encryption and not point us at
/// the person's own router or computer.
fn acceptable_mirror(u: &Url, from: &Url) -> bool {
    matches!(u.scheme(), "http" | "https")
        && !(from.scheme() == "https" && u.scheme() == "http")
        && (is_public(u) || !is_public(from))
        && u != from
}

pub(crate) fn is_public(u: &Url) -> bool {
    match u.host() {
        Some(url::Host::Domain(d)) => {
            let d = d.trim_end_matches('.');
            !(d.eq_ignore_ascii_case("localhost")
                || d.ends_with(".localhost")
                || d.ends_with(".local")
                || !d.contains('.'))
        }
        Some(url::Host::Ipv4(a)) => !local_v4(a),
        Some(url::Host::Ipv6(a)) => match a.to_ipv4_mapped() {
            Some(v4) => !local_v4(v4),
            None => {
                !(a.is_loopback()
                    || a.is_unspecified()
                    || a.is_unique_local()
                    || a.is_unicast_link_local())
            }
        },
        None => false,
    }
}

fn local_v4(a: std::net::Ipv4Addr) -> bool {
    let o = a.octets();
    a.is_loopback()
        || a.is_private()
        || a.is_link_local()
        || a.is_unspecified()
        || (o[0] == 100 && (64..128).contains(&o[1]))
}

/// The innermost reason is the useful one; links are left out on purpose.
pub fn explain(e: &(dyn std::error::Error + 'static)) -> String {
    let mut cur = e;
    while let Some(next) = cur.source() {
        cur = next;
    }
    cur.to_string()
}

/// `If-Range` only works with a strong tag (RFC 9110 §13.1.5).
pub fn strong(etag: &Option<String>) -> Option<&str> {
    etag.as_deref()
        .map(str::trim)
        .filter(|t| t.starts_with('"') && t.len() > 2)
}

pub fn looks_like_html(b: &[u8]) -> bool {
    let b = b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(b);
    let s = String::from_utf8_lossy(&b[..b.len().min(256)])
        .trim_start()
        .to_ascii_lowercase();
    s.starts_with("<!doctype html") || s.starts_with("<html")
}

pub fn is_html_type(ct: &Option<String>) -> bool {
    let t = ct
        .as_deref()
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    t == "text/html" || t == "application/xhtml+xml"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges() {
        assert_eq!(content_range("bytes 0-99/1000"), Some((0, 100, Some(1000))));
        assert_eq!(content_range("bytes 5-9/*"), Some((5, 10, None)));
        for bad in [
            "bytes 9-5/10",
            "bytes 0-10/10",
            "items 0-1/2",
            "bytes */10",
            "",
        ] {
            assert_eq!(content_range(bad), None, "{bad}");
        }
    }

    #[test]
    fn digests() {
        let b64 = "47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=";
        let hex = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        assert_eq!(
            parse_digest(&format!("sha-256=:{b64}:")).as_deref(),
            Some(hex)
        );
        assert_eq!(
            parse_digest(&format!("md5=abc, SHA-256={b64}")).as_deref(),
            Some(hex)
        );
        assert_eq!(parse_digest("sha-256=:AAAA:"), None);
    }

    #[test]
    fn mirrors_cannot_point_at_home_or_drop_encryption() {
        let from = Url::parse("https://example.com/f").unwrap();
        let ok = |s: &str| acceptable_mirror(&Url::parse(s).unwrap(), &from);
        assert!(ok("https://mirror.example.net/f"));
        for bad in [
            "http://mirror.example.net/f",
            "https://192.168.1.1/reboot",
            "https://localhost/f",
            "https://router/f",
            "https://[::1]/f",
            "https://[::ffff:10.0.0.1]/f",
            "ftp://mirror.example.net/f",
        ] {
            assert!(!ok(bad), "{bad}");
        }
    }

    #[test]
    fn link_header_splitting() {
        let v =
            r#"<https://a/x,y>; rel=duplicate; pri=2, <https://b/>; rel="duplicate"; title="p,q""#;
        assert_eq!(split_links(v).len(), 2);
    }

    #[test]
    fn strong_tags() {
        assert!(strong(&Some("\"abc\"".into())).is_some());
        assert!(strong(&Some("W/\"abc\"".into())).is_none());
        assert!(strong(&None).is_none());
    }
}
