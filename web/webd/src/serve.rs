// Copyright (C), 2026 Quartz Systems. Some rights reserved. This work is
// licensed under the terms of the MIT license which can be found in the
// root directory of this project.

//! What answers a request. On 443 ([`Site`]): the stylesheet with its
//! validators, the pages ([`Pages`]); `qsweb` gives every answer its
//! security headers, and the console adds [`HSTS`]. On 80 ([`Redirect`]): nothing but a
//! redirect to the same path on 443.

use std::fmt::Write as _;
use std::sync::Arc;

use qsweb::http::{Handler, Peer, Request, Response};

use crate::product::{BRAND, CSS_PATH, NAV_PATH, PREFIX};

/// HSTS as the console sends it: none kept. With a self-signed
/// certificate a recorded policy would leave a browser no way past its
/// warning, so the console answers before `qsweb` adds its own.
pub const HSTS: &str = "max-age=0";

/// QS/MC's rules after `qsweb`'s stylesheet: a visited link keeps the
/// link's blue; a list of checkboxes that drops down.
pub const CSS_MORE: &str = "
/* QS/MC: a visited link keeps the link's colour. */
a:visited { color: #0000cc; }
/* QS/MC: a list of checkboxes that drops down (a switch's uplink). */
details.pick { display: inline-block; min-width: 300px; border: 1px solid #7f9db9; background: #ffffff; padding: 1px 4px; }
details.pick summary { cursor: pointer; }
details.pick label { display: block; white-space: nowrap; padding: 1px 0; }
";

/// The stylesheet served: `qsweb::CSS`, then [`CSS_MORE`].
pub fn css() -> &'static [u8] {
    static CSS: std::sync::LazyLock<Vec<u8>> =
        std::sync::LazyLock::new(|| [qsweb::CSS, CSS_MORE.as_bytes()].concat());
    &CSS
}

/// The stylesheet's entity tag: its SHA-256, the first 16 hex digits.
pub fn css_etag() -> String {
    etag(css())
}

/// `bytes`' entity tag: their SHA-256, the first 16 hex digits.
fn etag(bytes: &[u8]) -> String {
    let sum = x509kit::crypto::sha256(bytes);
    let mut tag = String::from("\"");
    for b in &sum[..8] {
        let _ = write!(tag, "{b:02x}");
    }
    tag.push('"');
    tag
}

/// `r` with the console's [`HSTS`]; `qsweb` adds the other headers
/// it lacks. A page that set its own policy keeps it: the terminal
/// window alone does, for its script.
pub fn secured(r: Response) -> Response {
    r.with("Strict-Transport-Security", HSTS)
}

/// The stylesheet, or `304` when the client has it.
pub fn stylesheet(req: &Request) -> Response {
    asset(req, css(), "text/css")
}

/// The navigation script (`qsweb::NAV_JS`), or `304` when the client
/// has it.
pub fn nav_script(req: &Request) -> Response {
    asset(req, qsweb::NAV_JS, "text/javascript; charset=utf-8")
}

fn asset(req: &Request, bytes: &[u8], kind: &str) -> Response {
    let etag = etag(bytes);
    if req
        .header("if-none-match")
        .is_some_and(|tags| tags.split(',').any(|t| t.trim() == etag))
    {
        return Response::new(304, kind, Vec::new())
            .with("ETag", &etag)
            .with("Cache-Control", "max-age=3600");
    }
    Response::new(200, kind, bytes.to_vec())
        .with("ETag", &etag)
        .with("Cache-Control", "max-age=3600")
}

/// The pages: everything under the prefix but the stylesheet.
pub trait Pages: Send + Sync {
    /// The answer to `req`.
    fn page(&self, req: &Request, peer: &Peer) -> Response;

    /// The server has started with `certs`, which the pages may show
    /// and replace.
    fn started(&self, _certs: Arc<crate::tls::Certs>) {}

    /// Whether a connection from `ip` is answered at all (Allow web UI
    /// from). One that is not is closed at once.
    fn admits(&self, _ip: std::net::IpAddr) -> bool {
        true
    }

    /// Whether `req`'s body is read by the page as it arrives
    /// ([`Pages::page_stream`]) rather than whole first: an upload.
    fn streams(&self, _req: &Request, _peer: &Peer) -> bool {
        false
    }

    /// The answer to `req`, whose body is read from `body`.
    fn page_stream(&self, req: &Request, _body: &mut dyn std::io::Read, peer: &Peer) -> Response {
        self.page(req, peer)
    }
}

/// No pages: the stylesheet only, every other path not found.
pub struct NoPages;

impl Pages for NoPages {
    fn page(&self, _req: &Request, _peer: &Peer) -> Response {
        qsweb::http::plain(404, "There is no such page.")
    }
}

/// The console on 443.
pub struct Site {
    /// The pages.
    pub pages: Arc<dyn Pages>,
}

impl Handler for Site {
    fn server(&self) -> String {
        BRAND.server_header()
    }

    fn handle(&self, req: &Request, peer: &Peer) -> Response {
        let r = if req.path == CSS_PATH {
            if req.method == "GET" || req.method == "HEAD" {
                stylesheet(req)
            } else {
                qsweb::http::plain(405, "The stylesheet is only read.")
            }
        } else if req.path == NAV_PATH {
            if req.method == "GET" || req.method == "HEAD" {
                nav_script(req)
            } else {
                qsweb::http::plain(405, "The script is only read.")
            }
        } else if req.path == "/" || req.path == PREFIX {
            Response::redirect(&format!("{PREFIX}/"))
        } else {
            self.pages.page(req, peer)
        };
        secured(r)
    }

    fn streams(&self, req: &Request, peer: &Peer) -> bool {
        req.path != CSS_PATH && req.path != NAV_PATH && self.pages.streams(req, peer)
    }

    fn handle_stream(&self, req: &Request, body: &mut dyn std::io::Read, peer: &Peer) -> Response {
        secured(self.pages.page_stream(req, body, peer))
    }
}

/// Port 80: every request is sent to 443 of the console itself.
pub struct Redirect {
    /// The console's host name.
    pub host: String,
    /// The address the request came to, as a URL names it.
    pub local: String,
}

/// The address `ip` as a URL's host names it.
pub fn url_host(ip: std::net::IpAddr) -> String {
    match ip {
        std::net::IpAddr::V4(v4) => v4.to_string(),
        std::net::IpAddr::V6(v6) => format!("[{v6}]"),
    }
}

/// Where a request on 80 is sent: the host it asked for, without its
/// port, when that names the console (`local`, the address it came to,
/// or `name`, its host name, alone or with a domain), else `local`; its
/// path and query. A redirect never leaves the console.
pub fn https_location(req: &Request, name: &str, local: &str) -> String {
    let asked = req
        .header("host")
        .map(str::trim)
        .filter(|h| !h.is_empty() && h.bytes().all(|b| b.is_ascii_graphic()))
        .unwrap_or("");
    // `[v6]:port` keeps its brackets; `name:port` loses the port.
    let asked = match asked.rsplit_once(':') {
        Some((h, p)) if p.bytes().all(|b| b.is_ascii_digit()) && !h.ends_with(':') => h,
        _ => asked,
    };
    let first = asked.split('.').next().unwrap_or("");
    let named = !name.is_empty()
        && first.eq_ignore_ascii_case(name)
        && asked
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
    let host = if named || asked.eq_ignore_ascii_case(local) {
        asked
    } else {
        local
    };
    // A target that is not a path would join the host: `/` instead.
    if !req.path.starts_with('/') {
        return format!("https://{host}/");
    }
    let mut to = format!("https://{host}{}", req.path);
    if !req.query.is_empty() {
        to.push('?');
        to.push_str(&req.query);
    }
    to
}

impl Handler for Redirect {
    fn server(&self) -> String {
        BRAND.server_header()
    }

    fn handle(&self, req: &Request, _: &Peer) -> Response {
        Response::new(
            301,
            "text/plain; charset=utf-8",
            b"Moved to HTTPS.\n".to_vec(),
        )
        .with("Location", &https_location(req, &self.host, &self.local))
        .with("Cache-Control", "no-store")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(target: &str, host: Option<&str>) -> Request {
        let mut r = Request::new("GET", target);
        if let Some(h) = host {
            r.headers.push(("host".into(), h.into()));
        }
        r
    }

    #[test]
    fn port_80_sends_the_same_path_to_443() {
        let to = |target, host| https_location(&request(target, host), "QSMC123456", "10.0.0.1");
        assert_eq!(
            to("/qsmc/welcome?x=1", Some("qsmc123456.example:80")),
            "https://qsmc123456.example/qsmc/welcome?x=1"
        );
        assert_eq!(to("/", Some("QSMC123456")), "https://QSMC123456/");
        assert_eq!(to("/", Some("10.0.0.1:80")), "https://10.0.0.1/");
        assert_eq!(to("/", None), "https://10.0.0.1/");
        assert_eq!(to("/", Some("bad host\r\n")), "https://10.0.0.1/");
        assert_eq!(url_host("fe80::1".parse().unwrap()), "[fe80::1]");
    }

    /// A connection of bytes in and out.
    struct Duplex {
        input: std::io::Cursor<Vec<u8>>,
        output: Vec<u8>,
    }

    impl std::io::Read for Duplex {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.input.read(buf)
        }
    }

    impl std::io::Write for Duplex {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.output.extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_body_said_two_ways_is_refused_and_nothing_after_it() {
        // `qsweb` refuses it before its body is read and closes the
        // connection: the request smuggled after it is never answered.
        let site = Site {
            pages: Arc::new(NoPages),
        };
        let peer = Peer {
            addr: "192.0.2.7:40000".parse().unwrap(),
            secure: true,
        };
        for framing in [
            "Content-Length: 4\r\nTransfer-Encoding: chunked\r\n",
            "Content-Length: 4\r\nContent-Length: 5\r\n",
            "Transfer-Encoding: gzip, chunked\r\n",
        ] {
            let bytes = format!(
                "POST /qsmc/signon HTTP/1.1\r\nHost: a\r\n{framing}\r\n0\r\n\r\nGET /qsmc/ HTTP/1.1\r\nHost: a\r\n\r\n"
            );
            let mut d = Duplex {
                input: std::io::Cursor::new(bytes.into_bytes()),
                output: Vec::new(),
            };
            qsweb::http::serve(&mut d, &peer, &site);
            let out = String::from_utf8_lossy(&d.output);
            assert!(out.starts_with("HTTP/1.1 400"), "{framing}: {out}");
            assert_eq!(out.matches("HTTP/1.1 ").count(), 1, "{framing}: {out}");
        }
    }

    #[test]
    fn a_redirect_never_leaves_the_console() {
        let to = |host| https_location(&request("/x", Some(host)), "QSMC123456", "10.0.0.1");
        for elsewhere in [
            "evil.example",
            "evil.example:80",
            "qsmc123456@evil.example",
            "10.0.0.2",
            "qsmc1234567.example",
            "[::1]:80",
        ] {
            assert_eq!(to(elsewhere), "https://10.0.0.1/x", "{elsewhere}");
        }
        // The fuzzer's: a target that is not a path joins no host.
        for target in ["..//qsmc/signon", ".evil.example/x", "@evil.example", ""] {
            let at = https_location(&request(target, None), "QSMC123456", "10.0.0.1");
            assert_eq!(at, "https://10.0.0.1/", "{target}");
        }
    }

    #[test]
    fn the_stylesheet_is_qsweb_s_with_validators() {
        let r = stylesheet(&request(CSS_PATH, None));
        assert_eq!(r.status, 200);
        assert_eq!(r.bytes(), css());
        assert!(r.bytes().starts_with(qsweb::CSS));
        let mut again = request(CSS_PATH, None);
        again.headers.push(("if-none-match".into(), css_etag()));
        assert_eq!(stylesheet(&again).status, 304);
    }

    #[test]
    fn the_script_is_qsweb_s_with_validators() {
        let r = nav_script(&request(NAV_PATH, None));
        assert_eq!(r.status, 200);
        assert_eq!(r.bytes(), qsweb::NAV_JS);
        let mut again = request(NAV_PATH, None);
        again
            .headers
            .push(("if-none-match".into(), etag(qsweb::NAV_JS)));
        assert_eq!(nav_script(&again).status, 304);
    }

    #[test]
    fn every_answer_carries_the_headers() {
        let site = Site {
            pages: Arc::new(NoPages),
        };
        let peer = Peer {
            addr: "192.0.2.9:50000".parse().unwrap(),
            secure: true,
        };
        let r = site.handle(&request("/qsmc/nothing", None), &peer);
        assert_eq!(r.status, 404);
        assert_eq!(r.header("Strict-Transport-Security"), Some(HSTS));
        let mut r = r;
        qsweb::http::headers::apply(&mut r, true);
        assert_eq!(
            r.header("Content-Security-Policy"),
            Some(qsweb::http::headers::CSP)
        );
        assert_eq!(r.header("X-Frame-Options"), Some("DENY"));
        assert_eq!(r.header("Cache-Control"), Some("no-store"));
        assert_eq!(r.header("Strict-Transport-Security"), Some(HSTS));
    }
}
