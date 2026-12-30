//! What add-ons may ask of the internet, and the only door they have to it: https, the sites on
//! their card, no cookies, and never this computer or the home network.

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use futures_util::StreamExt;
use futures_util::future::BoxFuture;
use reqwest::Method;
use url::Url;

use super::SITE;
use crate::hub::recipe::{on_hosts, open_address};
use crate::hub::{HOME, OWN_NAME, SILENT};

const MAX_REDIRECTS: usize = 5;

#[derive(Debug, Clone)]
pub(crate) struct Ask {
    pub method: Method,
    pub url: Url,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
    pub max: usize,
}

impl Ask {
    pub fn get(url: Url, max: usize) -> Ask {
        Ask {
            method: Method::GET,
            url,
            headers: Vec::new(),
            body: None,
            max,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Reply {
    pub status: u16,
    pub url: Option<Url>,
    /// Names in small letters.
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
}

/// Which sites may be asked.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Sites<'a> {
    Only(&'a [String]),
    /// Any on the open internet: the address of a package, which the user gave.
    Open,
}

impl Sites<'_> {
    fn allow(&self, url: &Url) -> bool {
        match self {
            Sites::Only(hosts) => on_hosts(hosts, url),
            Sites::Open => open_address(url),
        }
    }
}

/// The internet, or what stands for it in tests.
pub(crate) trait Wire: Send + Sync {
    fn lookup<'a>(&'a self, host: &'a str) -> BoxFuture<'a, Result<Vec<IpAddr>>>;
    /// One request; a redirect is an answer like any other. Connects to `to` where it is given.
    fn send<'a>(&'a self, ask: &'a Ask, to: Option<&'a [IpAddr]>) -> BoxFuture<'a, Result<Reply>>;
}

/// Whether an address belongs to the open internet.
pub(crate) fn open_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => open_v4(ip),
        IpAddr::V6(ip) => open_v6(ip),
    }
}

fn open_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(matches!(a, 0 | 10 | 127 | 224..)
        || (a == 100 && (64..128).contains(&b))
        || (a == 169 && b == 254)
        || (a == 172 && (16..32).contains(&b))
        || (a == 192 && b == 168)
        || (a == 192 && b == 0 && c == 0)
        || (a == 198 && (18..20).contains(&b)))
}

fn open_v6(ip: Ipv6Addr) -> bool {
    let s = ip.segments();
    let inner = |high: u16, low: u16| {
        let ([a, b], [c, d]) = (high.to_be_bytes(), low.to_be_bytes());
        open_v4(Ipv4Addr::new(a, b, c, d))
    };
    match s {
        // An IPv4 address in the clothes of an IPv6 one.
        [0, 0, 0, 0, 0, 0 | 0xffff, h, l] | [0x64, 0xff9b, 0, 0, 0, 0, h, l] => inner(h, l),
        [0x2002, h, l, ..] => inner(h, l),
        [0x64, 0xff9b, ..] => false,
        // Only 2000::/3 is given out on the internet.
        _ => s[0] & 0xe000 == 0x2000,
    }
}

/// Names of headers an add-on can't set: they would hide who is asking, or break the request.
const NOT_ITS_OWN: [&str; 12] = [
    "cookie",
    "host",
    "origin",
    "referer",
    "user-agent",
    "connection",
    "content-length",
    "expect",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
];

fn own_headers(headers: Vec<(String, String)>) -> Vec<(String, String)> {
    headers
        .into_iter()
        .map(|(n, v)| (n.trim().to_ascii_lowercase(), v))
        .filter(|(n, _)| {
            !NOT_ITS_OWN.contains(&n.as_str())
                && !["proxy-", "sec-"].iter().any(|p| n.starts_with(p))
        })
        .collect()
}

/// Asks for an address by the rules above. Behind a proxy it is the proxy that looks names up, so
/// there only the names can be checked.
pub(crate) async fn fetch(
    wire: &dyn Wire,
    sites: Sites<'_>,
    mut ask: Ask,
    proxied: bool,
) -> Result<Reply> {
    ask.headers = own_headers(ask.headers);
    for _ in 0..=MAX_REDIRECTS {
        let host = ask.url.host_str().unwrap_or_default().to_string();
        if !sites.allow(&ask.url) {
            bail!("{SITE}: {host}");
        }
        let to = if proxied {
            None
        } else {
            let found = wire.lookup(&host).await?;
            if found.is_empty() {
                bail!(SILENT);
            }
            if !found.iter().all(|ip| open_ip(*ip)) {
                bail!(HOME);
            }
            Some(found)
        };
        let mut reply = wire.send(&ask, to.as_deref()).await?;
        if reply.body.len() > ask.max {
            bail!("the answer is larger than {} MB", ask.max >> 20);
        }
        let next = matches!(reply.status, 301 | 302 | 303 | 307 | 308)
            .then(|| reply.headers.get("location"))
            .flatten()
            .and_then(|l| ask.url.join(l).ok());
        let Some(next) = next else {
            reply.url = Some(ask.url);
            return Ok(reply);
        };
        let turned = reply.status == 303 || (reply.status < 303 && ask.method == Method::POST);
        if turned && ask.method != Method::HEAD {
            ask.method = Method::GET;
            ask.body = None;
            ask.headers.retain(|(n, _)| n != "content-type");
        }
        // A key is for the site it was given to.
        if next.host_str() != ask.url.host_str() {
            ask.headers
                .retain(|(n, _)| n.starts_with("accept") || n == "content-type");
        }
        ask.url = next;
    }
    bail!("too many redirects")
}

/// The answer as text, whatever letters the site uses.
pub(crate) fn text(reply: &Reply) -> String {
    let body = &reply.body;
    if let Ok(s) = std::str::from_utf8(body) {
        return s.trim_start_matches('\u{feff}').to_string();
    }
    let named = |s: &str| {
        let s = s.to_ascii_lowercase();
        s.split("charset=").skip(1).find_map(|s| {
            let name: String = s
                .trim_start_matches(['"', '\''])
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || "-_".contains(*c))
                .collect();
            encoding_rs::Encoding::for_label(name.as_bytes())
        })
    };
    let start = String::from_utf8_lossy(&body[..body.len().min(4096)]);
    reply
        .headers
        .get("content-type")
        .and_then(|t| named(t))
        .or_else(|| named(&start))
        .unwrap_or(encoding_rs::UTF_8)
        .decode(body)
        .0
        .into_owned()
}

/// The internet itself.
pub(crate) struct Real {
    /// The proxy of ADM's settings.
    pub proxy: Option<String>,
}

impl Wire for Real {
    fn lookup<'a>(&'a self, host: &'a str) -> BoxFuture<'a, Result<Vec<IpAddr>>> {
        Box::pin(async move {
            let found = tokio::time::timeout(
                Duration::from_secs(10),
                tokio::net::lookup_host((host, 443)),
            )
            .await
            .map_err(|_| anyhow!(SILENT))?
            .map_err(|_| anyhow!(SILENT))?;
            Ok(found.map(|a| a.ip()).collect())
        })
    }

    fn send<'a>(&'a self, ask: &'a Ask, to: Option<&'a [IpAddr]>) -> BoxFuture<'a, Result<Reply>> {
        Box::pin(async move {
            let mut b = reqwest::Client::builder()
                .user_agent(OWN_NAME)
                .connect_timeout(Duration::from_secs(10))
                .timeout(Duration::from_secs(30))
                .redirect(reqwest::redirect::Policy::none());
            if let Some(proxy) = &self.proxy {
                b = b.proxy(reqwest::Proxy::all(proxy)?);
            }
            if let (Some(ips), Some(host)) = (to, ask.url.host_str()) {
                let port = ask.url.port_or_known_default().unwrap_or(443);
                let at: Vec<SocketAddr> = ips.iter().map(|ip| (*ip, port).into()).collect();
                b = b.resolve_to_addrs(host, &at);
            }
            let mut req = b.build()?.request(ask.method.clone(), ask.url.clone());
            for (name, value) in &ask.headers {
                req = req.header(name, value);
            }
            if let Some(body) = &ask.body {
                req = req.body(body.clone());
            }
            let resp = req.send().await.map_err(|_| anyhow!(SILENT))?;
            let headers = resp.headers().iter().map(|(n, v)| {
                let value = String::from_utf8_lossy(v.as_bytes()).into_owned();
                (n.as_str().to_string(), value)
            });
            let mut reply = Reply {
                status: resp.status().as_u16(),
                // Cookies aren't kept, so nobody is told about them.
                headers: headers.filter(|(n, _)| n != "set-cookie").collect(),
                ..Default::default()
            };
            let mut parts = resp.bytes_stream();
            while let Some(part) = parts.next().await {
                reply
                    .body
                    .extend_from_slice(&part.map_err(|_| anyhow!(SILENT))?);
                // One byte too many is enough to know.
                if reply.body.len() > ask.max {
                    break;
                }
            }
            Ok(reply)
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use parking_lot::Mutex;

    type Answer = Box<dyn Fn(&Ask) -> Reply + Send + Sync>;

    /// An internet with a few sites, which notes what is asked.
    pub struct Made {
        pub names: BTreeMap<String, Vec<IpAddr>>,
        pub answer: Answer,
        pub asked: Mutex<Vec<(Ask, Option<Vec<IpAddr>>)>>,
        pub looked: Mutex<Vec<String>>,
    }

    impl Made {
        pub fn new(answer: impl Fn(&Ask) -> Reply + Send + Sync + 'static) -> Made {
            Made {
                names: BTreeMap::new(),
                answer: Box::new(answer),
                asked: Mutex::default(),
                looked: Mutex::default(),
            }
        }
        pub fn urls(&self) -> Vec<String> {
            self.asked
                .lock()
                .iter()
                .map(|(a, _)| a.url.to_string())
                .collect()
        }
    }

    impl Wire for Made {
        fn lookup<'a>(&'a self, host: &'a str) -> BoxFuture<'a, Result<Vec<IpAddr>>> {
            Box::pin(async move {
                self.looked.lock().push(host.into());
                Ok(self
                    .names
                    .get(host)
                    .cloned()
                    .unwrap_or(vec![[1, 1, 1, 1].into()]))
            })
        }
        fn send<'a>(
            &'a self,
            ask: &'a Ask,
            to: Option<&'a [IpAddr]>,
        ) -> BoxFuture<'a, Result<Reply>> {
            Box::pin(async move {
                self.asked.lock().push((ask.clone(), to.map(<[_]>::to_vec)));
                if ask.url.path() == "/never" {
                    std::future::pending::<()>().await;
                }
                Ok((self.answer)(ask))
            })
        }
    }

    pub fn says(body: &str) -> Reply {
        Reply {
            status: 200,
            body: body.into(),
            ..Default::default()
        }
    }

    fn leads(status: u16, to: &str) -> Reply {
        Reply {
            status,
            headers: [("location".to_string(), to.to_string())].into(),
            ..Default::default()
        }
    }

    fn get(url: &str) -> Ask {
        Ask::get(Url::parse(url).unwrap(), 1000)
    }

    fn hosts() -> Vec<String> {
        vec!["a.org".into()]
    }

    #[test]
    fn home_addresses_are_not_open() {
        for ip in [
            "0.0.0.0",
            "0.1.2.3",
            "10.0.0.1",
            "100.64.0.1",
            "100.127.255.255",
            "127.0.0.1",
            "169.254.169.254",
            "172.16.0.1",
            "172.31.255.255",
            "192.0.0.1",
            "192.168.1.1",
            "198.18.0.1",
            "198.19.255.255",
            "224.0.0.1",
            "240.0.0.1",
            "255.255.255.255",
            "::1",
            "::",
            "fc00::1",
            "fdff::1",
            "fe80::1",
            "ff02::1",
            "::ffff:192.168.1.1",
            "::10.0.0.1",
            "64:ff9b::7f00:1",
            "2002:c0a8:101::1",
        ] {
            assert!(!open_ip(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "1.1.1.1",
            "100.63.0.1",
            "172.32.0.1",
            "192.1.0.1",
            "2606:4700:4700::1111",
            "::ffff:1.1.1.1",
            "64:ff9b::101:101",
        ] {
            assert!(open_ip(ip.parse().unwrap()), "{ip}");
        }
    }

    #[tokio::test]
    async fn a_site_may_have_letters_of_its_own() {
        let net = Made::new(|_| says("ok"));
        let hosts = ["örnek.com.tr".to_string()];
        for url in ["https://örnek.com.tr/x", "https://www.xn--rnek-4qa.com.tr/"] {
            let r = fetch(&net, Sites::Only(&hosts), get(url), false).await;
            assert!(r.is_ok(), "{url}: {:?}", r.err());
        }
        let r = fetch(
            &net,
            Sites::Only(&hosts),
            get("https://ornek.com.tr/"),
            false,
        )
        .await;
        assert!(r.is_err());
    }

    #[tokio::test]
    async fn only_the_named_sites_are_asked() {
        let net = Made::new(|_| says("ok"));
        for url in ["https://a.org/x", "https://x.a.org/"] {
            let r = fetch(&net, Sites::Only(&hosts()), get(url), false)
                .await
                .unwrap();
            assert_eq!(
                (r.body.as_slice(), r.url.unwrap().as_str()),
                (&b"ok"[..], url)
            );
        }
        for url in [
            "https://ba.org/",
            "http://a.org/",
            "https://a.org.evil.org/",
            "https://1.1.1.1/",
            "https://u:p@a.org/",
        ] {
            let e = fetch(&net, Sites::Only(&hosts()), get(url), false)
                .await
                .unwrap_err();
            assert!(e.to_string().starts_with(SITE), "{e}");
        }
        assert_eq!(net.urls().len(), 2);
        assert!(
            fetch(&net, Sites::Open, get("https://b.org/"), false)
                .await
                .is_ok()
        );
        assert!(
            fetch(&net, Sites::Open, get("https://nas.local/"), false)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn a_redirect_is_checked_each_time() {
        let net = Made::new(|a| match a.url.path() {
            "/out" => leads(302, "https://evil.org/"),
            "/in" => leads(302, "https://x.a.org/end"),
            "/round" => leads(302, "/round"),
            "/post" => leads(303, "/end"),
            "/keep" => leads(307, "/end"),
            _ => says("end"),
        });
        let h = hosts();
        let ask = |p: &str| {
            fetch(
                &net,
                Sites::Only(&h),
                get(&format!("https://a.org{p}")),
                false,
            )
        };
        assert!(
            ask("/out")
                .await
                .unwrap_err()
                .to_string()
                .contains("evil.org")
        );
        assert_eq!(net.urls(), ["https://a.org/out"]);
        assert_eq!(
            ask("/in").await.unwrap().url.unwrap().as_str(),
            "https://x.a.org/end"
        );
        net.asked.lock().clear();
        assert!(ask("/round").await.is_err());
        assert_eq!(net.urls().len(), 1 + MAX_REDIRECTS);
        for (path, method, body) in [("/post", Method::GET, false), ("/keep", Method::POST, true)] {
            net.asked.lock().clear();
            let ask = Ask {
                method: Method::POST,
                body: Some(b"q=1".to_vec()),
                ..get(&format!("https://a.org{path}"))
            };
            fetch(&net, Sites::Only(&hosts()), ask, false)
                .await
                .unwrap();
            let asked = net.asked.lock();
            let last = &asked.last().unwrap().0;
            assert_eq!((last.method.clone(), last.body.is_some()), (method, body));
        }
    }

    #[tokio::test]
    async fn a_name_that_leads_home_is_not_asked() {
        let mut net = Made::new(|_| says("router"));
        net.names.insert(
            "a.org".into(),
            vec![[1, 1, 1, 1].into(), [192, 168, 1, 1].into()],
        );
        net.names.insert("x.a.org".into(), vec![]);
        for url in ["https://a.org/", "https://x.a.org/"] {
            assert!(
                fetch(&net, Sites::Only(&hosts()), get(url), false)
                    .await
                    .is_err()
            );
        }
        assert!(net.urls().is_empty());
    }

    #[tokio::test]
    async fn the_checked_address_is_the_one_used() {
        let mut net = Made::new(|_| says(""));
        let ips = vec![IpAddr::from([1, 2, 3, 4]), "2606:4700::1".parse().unwrap()];
        net.names.insert("a.org".into(), ips.clone());
        fetch(&net, Sites::Only(&hosts()), get("https://a.org/"), false)
            .await
            .unwrap();
        assert_eq!(net.asked.lock()[0].1.as_ref(), Some(&ips));
    }

    #[tokio::test]
    async fn behind_a_proxy_names_are_not_looked_up() {
        let net = Made::new(|_| says(""));
        fetch(&net, Sites::Only(&hosts()), get("https://a.org/"), true)
            .await
            .unwrap();
        assert!(net.looked.lock().is_empty() && net.asked.lock()[0].1.is_none());
        assert!(
            fetch(&net, Sites::Only(&hosts()), get("https://b.org/"), true)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn some_headers_cannot_be_set() {
        let net = Made::new(|a| {
            if a.url.path() == "/" {
                leads(302, "https://x.a.org/end")
            } else {
                says("")
            }
        });
        let set = [
            "cookie",
            "Host",
            "ORIGIN",
            "referer",
            "user-agent",
            "Content-Length",
            "Proxy-Authorization",
            "Authorization",
            "X-Api-Key",
            "Accept",
        ];
        let headers = set
            .iter()
            .map(|n| (n.to_string(), "1".to_string()))
            .collect();
        fetch(
            &net,
            Sites::Only(&hosts()),
            Ask {
                headers,
                ..get("https://a.org/")
            },
            false,
        )
        .await
        .unwrap();
        let asked = net.asked.lock();
        let names = |n: usize| {
            asked[n]
                .0
                .headers
                .iter()
                .map(|h| h.0.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(names(0), ["authorization", "x-api-key", "accept"]);
        // A key is for the site it was given to.
        assert_eq!(names(1), ["accept"]);
    }

    #[test]
    fn old_letters_are_read() {
        let (body, ..) = encoding_rs::WINDOWS_1254.encode("ışığın gölgesi");
        let mut r = Reply {
            body: body.to_vec(),
            ..Default::default()
        };
        r.headers.insert(
            "content-type".into(),
            "text/html; Charset=\"windows-1254\"".into(),
        );
        assert_eq!(text(&r), "ışığın gölgesi");
        let (page, ..) =
            encoding_rs::WINDOWS_1254.encode("<meta charset='windows-1254'>ışığın gölgesi");
        let r = Reply {
            body: page.to_vec(),
            ..Default::default()
        };
        assert!(text(&r).ends_with("ışığın gölgesi"));
        // What says it is Latin and isn't.
        let mut r = says("ئۇيغۇر");
        r.headers.insert(
            "content-type".into(),
            "text/plain; charset=iso-8859-1".into(),
        );
        assert_eq!(text(&r), "ئۇيغۇر");
    }

    #[tokio::test]
    async fn too_large_an_answer_is_refused() {
        let net = Made::new(|_| says(&"x".repeat(1001)));
        assert!(
            fetch(&net, Sites::Only(&hosts()), get("https://a.org/"), false)
                .await
                .is_err()
        );
    }
}
