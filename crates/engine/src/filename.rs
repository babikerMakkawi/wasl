//! Choosing a safe name. The server's suggestion is untrusted input: it must
//! never escape the folder, hide its real type, or hit a Windows device name.

use percent_encoding::percent_decode_str;
use url::Url;

const MAX_BYTES: usize = 180; // leaves room for " (12)" and ".part.thrust"

pub fn sanitize(raw: &str) -> Option<String> {
    // Only the last path component, whichever separator was used.
    let last = raw.rsplit(['/', '\\']).next().unwrap_or("");
    let mut s: String = last
        .chars()
        .filter(|c| !c.is_control() && !is_direction_override(*c))
        .map(|c| {
            if matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    // Windows drops trailing dots and spaces; leading dots make hidden files.
    s = s
        .trim()
        .trim_end_matches(['.', ' '])
        .trim_start_matches(['.', ' '])
        .to_string();
    if s.is_empty() {
        return None;
    }
    let stem = s
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    if is_device_name(&stem) {
        s.insert(0, '_');
    }
    Some(shorten(&s))
}

/// These characters can make "evil<U+202E>gpj.exe" look like "evilexe.jpg".
/// Normal Arabic and Hebrew letters are untouched.
fn is_direction_override(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}' | '\u{061C}')
}

fn is_device_name(stem: &str) -> bool {
    if matches!(stem, "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$") {
        return true;
    }
    for p in ["COM", "LPT"] {
        if let Some(rest) = stem.strip_prefix(p) {
            let mut it = rest.chars();
            if let (Some(c), None) = (it.next(), it.next()) {
                return matches!(c, '0'..='9' | '¹' | '²' | '³');
            }
        }
    }
    false
}

fn shorten(s: &str) -> String {
    if s.len() <= MAX_BYTES {
        return s.to_string();
    }
    let (stem, ext) = split_ext(s);
    let mut end = MAX_BYTES - ext.len();
    while !stem.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{}", stem[..end].trim_end_matches(['.', ' ']), ext)
}

/// "a.tar.gz" -> ("a", ".tar.gz"); "a.b" -> ("a", ".b")
pub fn split_ext(s: &str) -> (&str, &str) {
    let Some(i) = s.rfind('.') else {
        return (s, "");
    };
    if i == 0 || s.len() - i > 12 {
        return (s, "");
    }
    if let Some(j) = s[..i].rfind('.')
        && j > 0
        && s[j..i].eq_ignore_ascii_case(".tar")
    {
        return s.split_at(j);
    }
    s.split_at(i)
}

/// These files are packed by nature. Many servers call that an "encoding".
pub fn is_compressed(name: &str) -> bool {
    let all = [
        "gz", "tgz", "svgz", "vgz", "z", "br", "zst", "tzst", "xz", "txz", "bz2", "tbz2", "zip",
        "7z", "rar", "emz", "wmz", "apk", "deb", "rpm", "crate",
    ];
    all.contains(&extension(name).as_str())
}

pub fn extension(s: &str) -> String {
    split_ext(s)
        .1
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// RFC 6266: `filename*` wins over `filename`.
pub fn from_content_disposition(v: &str) -> Option<String> {
    let mut plain = None;
    let mut extended = None;
    for (k, v) in params(v) {
        match k.as_str() {
            "filename*" => {
                let mut it = v.splitn(3, '\'');
                if let (Some(cs), Some(_), Some(val)) = (it.next(), it.next(), it.next()) {
                    let raw: Vec<u8> = percent_decode_str(val).collect();
                    extended = Some(if cs.eq_ignore_ascii_case("iso-8859-1") {
                        raw.iter().map(|b| *b as char).collect()
                    } else {
                        String::from_utf8_lossy(&raw).into_owned()
                    });
                }
            }
            "filename" => {
                // Many servers percent-encode here although they should not.
                let d = percent_decode_str(&v).decode_utf8().map(|c| c.into_owned());
                plain = Some(d.unwrap_or(v));
            }
            _ => {}
        }
    }
    extended
        .and_then(|s| sanitize(&s))
        .or_else(|| plain.and_then(|s| sanitize(&s)))
}

/// Split `a; k=v; k2="v;2"` into parameters, honouring quotes.
pub(crate) fn params(v: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut parts = Vec::new();
    let (mut quoted, mut esc) = (false, false);
    for c in v.chars() {
        if esc {
            cur.push(c);
            esc = false;
        } else if quoted && c == '\\' {
            esc = true;
        } else if c == '"' {
            quoted = !quoted;
        } else if c == ';' && !quoted {
            parts.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    parts.push(cur);
    for p in parts {
        if let Some((k, v)) = p.split_once('=') {
            out.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
        }
    }
    out
}

pub fn from_url(u: &Url) -> Option<String> {
    let seg = u.path_segments()?.rfind(|s| !s.is_empty())?;
    sanitize(&percent_decode_str(seg).decode_utf8_lossy())
}

/// Give nameless files a useful ending, so a double-click works.
pub fn with_type(name: String, content_type: Option<&str>) -> String {
    if !split_ext(&name).1.is_empty() {
        return name;
    }
    let ct = content_type
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let ext = match ct.as_str() {
        "application/pdf" => ".pdf",
        "application/zip" | "application/x-zip-compressed" => ".zip",
        "application/x-7z-compressed" => ".7z",
        "application/vnd.rar" | "application/x-rar-compressed" => ".rar",
        "application/gzip" | "application/x-gzip" => ".gz",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document" => ".docx",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" => ".xlsx",
        "application/vnd.openxmlformats-officedocument.presentationml.presentation" => ".pptx",
        "image/jpeg" => ".jpg",
        "image/png" => ".png",
        "image/webp" => ".webp",
        "image/gif" => ".gif",
        "audio/mpeg" => ".mp3",
        "audio/mp4" => ".m4a",
        "video/mp4" => ".mp4",
        "video/webm" => ".webm",
        "video/x-matroska" => ".mkv",
        "text/html" => ".html",
        "text/plain" => ".txt",
        _ => "",
    };
    format!("{name}{ext}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hostile_names_stay_in_the_folder() {
        for (raw, want) in [
            ("../../etc/passwd", "passwd"),
            ("..\\..\\Windows\\System32\\evil.dll", "evil.dll"),
            ("C:\\x\\a.exe", "a.exe"),
            ("C:evil.exe", "C_evil.exe"), // the curl CVE-2016-0754 shape
            ("file.txt:stream", "file.txt_stream"),
            ("CON", "_CON"),
            ("nul.txt", "_nul.txt"),
            ("com1.zip", "_com1.zip"),
            ("LPT¹.zip", "_LPT¹.zip"),
            ("report.pdf. . .", "report.pdf"),
            (".bashrc", "bashrc"),
            ("a\u{0}b\n.zip", "ab.zip"),
            ("evil\u{202E}gpj.exe", "evilgpj.exe"),
            ("تقرير سنوي.pdf", "تقرير سنوي.pdf"),
            ("command.zip", "command.zip"),
        ] {
            assert_eq!(sanitize(raw).as_deref(), Some(want), "{raw:?}");
        }
        for bad in ["", "..", ".", "/", "   ", "../"] {
            assert_eq!(sanitize(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn long_names_keep_their_type() {
        let n = sanitize(&format!("{}.tar.gz", "ملف".repeat(100))).unwrap();
        assert!(n.len() <= MAX_BYTES && n.ends_with(".tar.gz"));
    }

    #[test]
    fn content_disposition() {
        let f = |s| from_content_disposition(s);
        assert_eq!(f(r#"attachment; filename="a;b.zip""#).unwrap(), "a;b.zip");
        assert_eq!(
            f("attachment; filename=plain.zip; filename*=UTF-8''%D9%85%D9%84%D9%81.zip").unwrap(),
            "ملف.zip"
        );
        assert_eq!(
            f(r#"attachment; filename="..\\..\\x.exe""#).unwrap(),
            "x.exe"
        );
        assert_eq!(
            f("attachment; filename*=UTF-8''..%2F..%2Fx.sh").unwrap(),
            "x.sh"
        );
        assert_eq!(f("attachment; x-filename=no.zip"), None);
        assert_eq!(f("inline"), None);
    }

    #[test]
    fn types() {
        assert_eq!(
            with_type("get".into(), Some("application/pdf; x=1")),
            "get.pdf"
        );
        assert_eq!(with_type("a.iso".into(), Some("application/pdf")), "a.iso");
        assert_eq!(split_ext("v1.2 final"), ("v1", ".2 final"));
        assert_eq!(split_ext("x.tar.gz"), ("x", ".tar.gz"));
    }
}
