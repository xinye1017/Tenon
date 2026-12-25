//! 获取用户主动收藏的网页。边界见 `docs/adr/0007-capture-jobs-and-web.md`。

use std::{
    io::Read as _,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use encoding_rs::{Encoding, UTF_8};
use ureq::{
    Agent,
    http::Uri,
    tls::{RootCerts, TlsConfig, TlsProvider},
    unversioned::{
        resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver},
        transport::{DefaultConnector, NextTimeout},
    },
};
use url::Url;

use crate::html::{self, Article};

const MAX_BYTES: u64 = 5 * 1024 * 1024;
const MAX_REDIRECTS: usize = 5;
const CONNECT: Duration = Duration::from_secs(10);
const TOTAL: Duration = Duration::from_secs(30);
const RETRIES: [Duration; 2] = [Duration::from_secs(2), Duration::from_secs(8)];

/// 能够连接的地址与端口。测试以外总是 `Public`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    Public,
    #[cfg(test)]
    Local,
}

enum Failure {
    /// 稍后可能成功。
    Temporary(String),
    Final(String),
}

/// 请求网页并提取正文；失败时返回可以直接显示的原因。
pub fn fetch(url: &str, reach: Reach, cancelled: &AtomicBool) -> Result<Article, String> {
    let mut waits = RETRIES.iter();
    loop {
        let reason = match attempt(url, reach) {
            Ok(article) => return Ok(article),
            Err(Failure::Final(reason)) => return Err(reason),
            Err(Failure::Temporary(reason)) => reason,
        };
        let Some(wait) = waits.next() else {
            return Err(reason);
        };
        let wait = if reach == Reach::Public {
            *wait
        } else {
            Duration::ZERO
        };
        let until = Instant::now() + wait;
        while Instant::now() < until && !cancelled.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(50));
        }
        if cancelled.load(Ordering::Relaxed) {
            return Err("已取消".into());
        }
    }
}

fn attempt(url: &str, reach: Reach) -> Result<Article, Failure> {
    let started = Instant::now();
    let mut url = check_url(url, reach).map_err(Failure::Final)?;
    for _ in 0..=MAX_REDIRECTS {
        let left = TOTAL.saturating_sub(started.elapsed());
        let mut response = agent(reach, left)
            .get(url.as_str())
            .header(
                "accept",
                "text/html, application/xhtml+xml, text/plain;q=0.8",
            )
            .call()
            .map_err(failure)?;
        let status = response.status();
        if status.is_redirection() {
            let location = response.headers().get("location");
            let location = location.and_then(|value| value.to_str().ok());
            let next = location.and_then(|location| url.join(location).ok());
            let next = next.ok_or_else(|| Failure::Final("网页的重定向地址无效".into()))?;
            if url.scheme() == "https" && next.scheme() != "https" {
                return Err(Failure::Final("网页重定向到不加密的地址，已停止".into()));
            }
            url = check_url(next.as_str(), reach).map_err(Failure::Final)?;
            continue;
        }
        if status.as_u16() == 429 || status.is_server_error() {
            return Err(Failure::Temporary(format!("网站暂时无法访问（{status}）")));
        }
        if matches!(status.as_u16(), 401 | 403) {
            return Err(Failure::Final(format!(
                "网页需要登录或拒绝访问（{status}）"
            )));
        }
        if !status.is_success() {
            return Err(Failure::Final(format!("网站返回 {status}")));
        }
        return read(&mut response, &url);
    }
    Err(Failure::Final("网页重定向次数过多".into()))
}

fn check_url(url: &str, reach: Reach) -> Result<Url, String> {
    let url = Url::parse(url).map_err(|_| "网址无效".to_owned())?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("只能获取 http 与 https 网页".into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("网址中含有用户名或密码，没有请求".into());
    }
    let port = url.port_or_known_default();
    if reach == Reach::Public && !matches!(port, Some(80 | 443)) {
        return Err("只能访问 80 与 443 端口".into());
    }
    Ok(url)
}

/// 每次请求都用新的 `Agent`：不复用连接，也没有 Cookie。
fn agent(reach: Reach, left: Duration) -> Agent {
    let tls = TlsConfig::builder()
        .provider(TlsProvider::NativeTls)
        .root_certs(RootCerts::PlatformVerifier)
        .build();
    let config = Agent::config_builder()
        .max_redirects(0)
        .http_status_as_error(false)
        // 经代理访问时无法核对实际连接的地址。
        .proxy(None)
        .timeout_connect(Some(CONNECT))
        .timeout_global(Some(left))
        .tls_config(tls)
        .user_agent(concat!("Tenon/", env!("CARGO_PKG_VERSION")))
        .build();
    Agent::with_parts(
        config,
        DefaultConnector::default(),
        PublicResolver { reach },
    )
}

/// 连接时使用的就是这里返回的地址，因此再次解析域名不能绕过检查。
#[derive(Debug)]
struct PublicResolver {
    reach: Reach,
}

const BLOCKED: &str = "网址指向本机或内网，已停止";

impl Resolver for PublicResolver {
    fn resolve(
        &self,
        uri: &Uri,
        config: &ureq::config::Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let addresses = DefaultResolver::default().resolve(uri, config, timeout)?;
        let allowed =
            self.reach != Reach::Public || addresses.iter().all(|address| is_public(address.ip()));
        if allowed {
            Ok(addresses)
        } else {
            Err(ureq::Error::Io(std::io::Error::other(BLOCKED)))
        }
    }
}

fn is_public(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => is_public_v4(address),
        IpAddr::V6(address) => is_public_v6(address),
    }
}

fn is_public_v4(address: Ipv4Addr) -> bool {
    let [a, b, c, _] = address.octets();
    !(a == 0
        || a >= 224
        || address.is_loopback()
        || address.is_private()
        || address.is_link_local()
        || address.is_documentation()
        || (a == 100 && (64..128).contains(&b))
        || (a == 192 && b == 0 && c == 0)
        || (a == 192 && b == 88 && c == 99)
        || (a == 198 && matches!(b, 18 | 19)))
}

fn is_public_v6(address: Ipv6Addr) -> bool {
    let segments = address.segments();
    let [first, second, ..] = segments;
    let embedded = |high: u16, low: u16| {
        let ([a, b], [c, d]) = (high.to_be_bytes(), low.to_be_bytes());
        is_public_v4(Ipv4Addr::new(a, b, c, d))
    };
    if let Some(address) = address.to_ipv4_mapped() {
        return is_public_v4(address);
    }
    if segments[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
        return embedded(segments[6], segments[7]);
    }
    if first == 0x2002 {
        return embedded(second, segments[2]);
    }
    // 只有 2000::/3 是公网单播地址；其中 2001::/23 与文档地址除外。
    first & 0xe000 == 0x2000
        && !(first == 0x2001 && (second < 0x200 || second == 0xdb8))
        && !(first == 0x3fff && second < 0x1000)
}

fn failure(error: ureq::Error) -> Failure {
    match error {
        ureq::Error::Timeout(_) => Failure::Temporary("网页响应超时".into()),
        ureq::Error::HostNotFound => Failure::Final("找不到这个网站".into()),
        ureq::Error::Io(error) if error.to_string() == BLOCKED => Failure::Final(BLOCKED.into()),
        ureq::Error::Io(_) | ureq::Error::ConnectionFailed => {
            Failure::Temporary("无法连接网站".into())
        }
        ureq::Error::BodyExceedsLimit(_) => Failure::Final("网页超过 5 MiB".into()),
        error => Failure::Final(format!("无法获取网页：{error}")),
    }
}

fn read(response: &mut ureq::http::Response<ureq::Body>, url: &Url) -> Result<Article, Failure> {
    let kind = response
        .body()
        .mime_type()
        .unwrap_or("")
        .to_ascii_lowercase();
    let is_text = kind == "text/plain";
    if !is_text && !matches!(kind.as_str(), "text/html" | "application/xhtml+xml") {
        return Err(Failure::Final("内容不是网页或纯文本".into()));
    }
    let declared = response.body().charset().map(str::to_owned);
    let mut bytes = Vec::new();
    let mut body = response.body_mut().as_reader().take(MAX_BYTES + 1);
    body.read_to_end(&mut bytes).map_err(|error| {
        let error = ureq::Error::from(error);
        failure(error)
    })?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(Failure::Final("网页超过 5 MiB".into()));
    }
    let text = decode(&bytes, declared.as_deref());
    let article = if is_text {
        let markdown = html::plain(&text);
        (!markdown.is_empty()).then_some(Article {
            title: None,
            markdown,
        })
    } else {
        html::article(&text, url.as_str())
    };
    article.ok_or_else(|| Failure::Final("没有找到正文，网页可能需要登录或脚本才能显示".into()))
}

/// 依次采用 BOM、响应头、页面声明的编码，默认 UTF-8。
fn decode(bytes: &[u8], declared: Option<&str>) -> String {
    let start = &bytes[..bytes.len().min(1024)];
    let start = String::from_utf8_lossy(start).to_ascii_lowercase();
    let in_page = start.split_once("charset=").map(|(_, rest)| {
        let rest = rest.trim_start_matches(['"', '\'']);
        let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || "-_".contains(c)));
        &rest[..end.unwrap_or(rest.len())]
    });
    let encoding = declared
        .or(in_page)
        .and_then(|label| Encoding::for_label(label.as_bytes()))
        .unwrap_or(UTF_8);
    encoding.decode(bytes).0.into_owned()
}

#[cfg(test)]
pub(crate) mod tests {
    use std::{
        io::{BufRead as _, BufReader, Write as _},
        net::TcpListener,
        sync::{Arc, Mutex},
    };

    use super::*;

    /// 依次返回给定响应的本机服务器，并记下收到的请求。
    pub(crate) struct Server {
        pub url: String,
        pub requests: Arc<Mutex<Vec<String>>>,
    }

    pub(crate) fn serve(responses: Vec<Vec<u8>>) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let log = requests.clone();
        std::thread::spawn(move || {
            for response in responses {
                let (mut stream, _) = listener.accept().unwrap();
                let lines = BufReader::new(&stream).lines().map_while(Result::ok);
                let request: Vec<_> = lines.take_while(|line| !line.is_empty()).collect();
                log.lock().unwrap().push(request.join("\n"));
                let _ = stream.write_all(&response);
            }
        });
        Server { url, requests }
    }

    pub(crate) fn page(status: &str, headers: &str, body: &[u8]) -> Vec<u8> {
        let length = body.len();
        let head = format!(
            "HTTP/1.1 {status}\r\n{headers}content-length: {length}\r\nconnection: close\r\n\r\n"
        );
        [head.as_bytes(), body].concat()
    }

    pub(crate) const HTML: &str = "content-type: text/html\r\n";

    pub(crate) fn body() -> String {
        format!(
            "<title>榫卯</title><article><p>{}</p></article>",
            "正文".repeat(60)
        )
    }

    fn get(responses: Vec<Vec<u8>>) -> Result<Article, String> {
        let server = serve(responses);
        fetch(&server.url, Reach::Local, &AtomicBool::new(false))
    }

    #[test]
    fn only_public_addresses_are_allowed() {
        for blocked in [
            "0.0.0.0",
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "198.18.0.1",
            "192.0.2.1",
            "224.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "::127.0.0.1",
            "fe80::1",
            "fc00::1",
            "fec0::1",
            "ff02::1",
            "2001:db8::1",
            "2001::1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "64:ff9b::7f00:1",
            "2002:7f00:1::",
        ] {
            assert!(!is_public(blocked.parse().unwrap()), "{blocked}");
        }
        for allowed in [
            "1.1.1.1",
            "93.184.216.34",
            "172.32.0.1",
            "2606:4700:4700::1111",
            "::ffff:1.1.1.1",
            "64:ff9b::101:101",
        ] {
            assert!(is_public(allowed.parse().unwrap()), "{allowed}");
        }
    }

    #[test]
    fn local_names_and_unusual_addresses_are_not_requested() {
        let server = serve(vec![page("200 OK", HTML, body().as_bytes())]);
        for url in [
            "http://localhost/",
            "http://127.1/",
            "http://2130706433/",
            "http://0x7f.1/",
            "http://[::1]/",
            "http://[::ffff:127.0.0.1]/",
            "https://127.0.0.1/",
        ] {
            let error = fetch(url, Reach::Public, &AtomicBool::new(false)).unwrap_err();
            assert_eq!(error, BLOCKED, "{url}");
        }
        for url in [
            server.url.as_str(),
            "http://a:b@example.com/",
            "file:///c:/a",
            "ftp://a.cn",
        ] {
            assert!(
                fetch(url, Reach::Public, &AtomicBool::new(false)).is_err(),
                "{url}"
            );
        }
        assert!(server.requests.lock().unwrap().is_empty());
    }

    #[test]
    fn redirects_are_checked_again() {
        let error = check_url("http://example.com:8080/", Reach::Public).unwrap_err();
        assert!(error.contains("端口"));
        let to = |location: &str| page("302 Found", &format!("location: {location}\r\n"), b"");
        let article = get(vec![to("/next"), page("200 OK", HTML, body().as_bytes())]).unwrap();
        assert_eq!(article.title.as_deref(), Some("榫卯"));
        assert!(get(vec![to("file:///c:/a")]).unwrap_err().contains("http"));
        assert!(get(vec![to("/"); 6]).unwrap_err().contains("过多"));
    }

    #[test]
    fn requests_carry_no_cookies_or_credentials() {
        let cookie = page("302 Found", "set-cookie: a=1\r\nlocation: /b\r\n", b"");
        let server = serve(vec![cookie, page("200 OK", HTML, body().as_bytes())]);
        fetch(&server.url, Reach::Local, &AtomicBool::new(false)).unwrap();
        let requests = server.requests.lock().unwrap().join("\n").to_lowercase();
        assert_eq!(requests.matches("get /").count(), 2);
        assert!(!requests.contains("cookie:") && !requests.contains("authorization:"));
    }

    #[test]
    fn unusable_pages_explain_why() {
        let login = page("200 OK", HTML, "<form>登录<input></form>".as_bytes());
        assert!(get(vec![login]).unwrap_err().contains("登录"));
        assert!(
            get(vec![page("403 Forbidden", HTML, b"")])
                .unwrap_err()
                .contains("登录")
        );
        let pdf = page("200 OK", "content-type: application/pdf\r\n", b"%PDF");
        assert!(get(vec![pdf]).unwrap_err().contains("不是网页"));
        let large = page("200 OK", HTML, &vec![b'a'; MAX_BYTES as usize + 1]);
        assert!(get(vec![large]).unwrap_err().contains("5 MiB"));
    }

    #[test]
    fn temporary_failures_are_retried_twice() {
        let busy = page("503 Service Unavailable", HTML, b"");
        let ok = page("200 OK", HTML, body().as_bytes());
        assert!(get(vec![busy.clone(), busy.clone(), ok]).is_ok());
        assert!(get(vec![busy; 3]).unwrap_err().contains("503"));
        assert!(matches!(
            failure(ureq::Error::Timeout(ureq::Timeout::Global)),
            Failure::Temporary(_)
        ));
    }

    #[test]
    fn declared_encodings_are_used() {
        let (bytes, _, _) = encoding_rs::GBK.encode("<meta charset='gb2312'>中文");
        assert!(decode(&bytes, None).ends_with("中文"));
        assert!(decode(&bytes, Some("gbk")).ends_with("中文"));
        let plain = page(
            "200 OK",
            "content-type: text/plain\r\n",
            "一\n二".as_bytes(),
        );
        assert_eq!(get(vec![plain]).unwrap().markdown, "一  \n二\n");
    }
}
