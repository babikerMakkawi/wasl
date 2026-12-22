//! Magnet links.

use super::*;

/// What a magnet link says.
#[derive(Clone, Debug, PartialEq)]
pub struct Magnet {
    /// 40 characters, lower case. The same torrent always has the same.
    pub hash: String,
    pub name: Option<String>,
    pub(super) trackers: Vec<String>,
    pub(super) peers: Vec<SocketAddr>,
    /// Where the torrent file lies, and servers with the files themselves.
    pub(super) source: Option<String>,
    pub(super) servers: Vec<String>,
}

impl Magnet {
    pub fn parse(link: &str) -> Result<Self> {
        let bad = |s: &str| Error::BadTorrent(s.into());
        let u = url::Url::parse(link.trim()).map_err(|_| bad("the magnet link is damaged"))?;
        if u.scheme() != "magnet" {
            return Err(bad("this is not a magnet link"));
        }
        let mut m = Magnet {
            hash: String::new(),
            name: None,
            trackers: vec![],
            peers: vec![],
            source: None,
            servers: vec![],
        };
        let mut newer = false;
        for (k, v) in u.query_pairs() {
            match k.split('.').next().unwrap_or("") {
                "xt" => match v.strip_prefix("urn:btih:").map(Id20::from_str) {
                    Some(Ok(id)) => m.hash = id.as_string(),
                    Some(Err(_)) => return Err(bad("the magnet link is damaged")),
                    None => newer |= v.starts_with("urn:btmh:"),
                },
                "dn" if !v.trim().is_empty() => m.name = Some(v.trim().to_string()),
                "xs" | "as" if v.starts_with("http") => m.source = Some(v.into_owned()),
                "ws" => m.servers.push(v.into_owned()),
                "tr" => m.trackers.push(v.into_owned()),
                "x" if k == "x.pe" => m.peers.extend(v.parse::<SocketAddr>()),
                _ => {}
            }
        }
        match m.hash.is_empty() {
            false => Ok(m),
            true if newer => Err(bad("it only has the newer v2 format")),
            true => Err(bad("the magnet link has no fingerprint")),
        }
    }

    /// The torrent file lies on a computer of this network.
    pub(super) fn is_from_near(&self) -> bool {
        let u = self.source.as_deref().and_then(|s| url::Url::parse(s).ok());
        u.is_some_and(|u| !net::is_public(&u))
    }

    /// What Windows may write down about the files: the site, never the magnet link,
    /// as trackers of closed groups have a person's key in their address.
    pub(super) fn origin(&self) -> String {
        let u = self.source.as_deref().and_then(|s| url::Url::parse(s).ok());
        u.map_or("about:internet".into(), |u| net::origin(&u))
    }

    pub(super) fn link(&self) -> String {
        use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode as enc};
        let mut s = format!("magnet:?xt=urn:btih:{}", self.hash);
        if let Some(n) = &self.name {
            s += &format!("&dn={}", enc(n, NON_ALPHANUMERIC));
        }
        for t in &self.trackers {
            s += &format!("&tr={}", enc(t, NON_ALPHANUMERIC));
        }
        if let Some(x) = &self.source {
            s += &format!("&xs={}", enc(x, NON_ALPHANUMERIC));
        }
        s
    }
}

/// A magnet link as a page or a person gives it, without addresses in this network:
/// whoever wrote it must not make us ask a router for something. `adopt` keeps them, as
/// there the person has given the address of the torrent file.
pub fn from_outside(link: &str) -> String {
    let Some((head, query)) = link.split_once('?').filter(|_| is_magnet(link)) else {
        return link.to_string();
    };
    let near = |pair: &str| {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let v = percent_encoding::percent_decode_str(v).decode_utf8_lossy();
        // A key may have a number: "xs.1".
        let k = k.split('.').next().unwrap_or("").to_ascii_lowercase();
        matches!(k.as_str(), "xs" | "as" | "ws")
            && !url::Url::parse(&v).is_ok_and(|u| net::is_public(&u))
    };
    let rest: Vec<&str> = query.split('&').filter(|p| !near(p)).collect();
    format!("{head}?{}", rest.join("&"))
}

/// A magnet link from its parts. `source`: the address of the torrent file, or
/// nothing. None: that is no fingerprint.
pub fn magnet(hash: &str, name: &str, source: &str) -> Option<String> {
    let id = Id20::from_str(hash.trim()).ok()?;
    let m = Magnet {
        hash: id.as_string(),
        name: Some(name.to_string()).filter(|n| !n.is_empty()),
        trackers: vec![],
        peers: vec![],
        source: Some(source.to_string()).filter(|s| !s.is_empty()),
        servers: vec![],
    };
    Some(m.link())
}

/// The fingerprint in a magnet link. None: something else.
pub fn hash_of(link: &str) -> Option<String> {
    is_magnet(link)
        .then(|| Magnet::parse(link).ok())?
        .map(|m| m.hash)
}

pub fn is_magnet(link: &str) -> bool {
    link.get(..7)
        .is_some_and(|s| s.eq_ignore_ascii_case("magnet:"))
}
