//! A small client for the AUR's web API (aurweb RPC v5): one search
//! endpoint, a short timeout, and a 10 minute on-disk cache so typing
//! the same query twice doesn't hit the network twice.
//!
//! Nothing here is called from the UI thread -- see `aur::worker` for
//! the thread that owns these calls, so a slow or unreachable AUR can
//! never stall a keypress.

use std::io::Read;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use serde::Deserialize;

pub const DEFAULT_BASE_URL: &str = "https://aur.archlinux.org";
pub const TIMEOUT: Duration = Duration::from_secs(5);
pub const CACHE_TTL: Duration = Duration::from_secs(10 * 60);
/// aurweb rejects shorter search terms with "Query arg too small".
pub const MIN_QUERY_LEN: usize = 2;
/// aurweb's info endpoint accepts repeated `arg[]` query parameters;
/// keep request URLs comfortably under common proxy/server limits.
pub const INFO_BATCH_SIZE: usize = 150;
/// A popular term can match thousands of packages; nobody scrolls
/// that far in a TUI, and the response body is capped regardless.
const MAX_BODY_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct AurPackage {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Version")]
    pub version: String,
    #[serde(rename = "Description", default)]
    pub description: Option<String>,
    #[serde(rename = "URL", default)]
    pub url: Option<String>,
    #[serde(rename = "NumVotes", default)]
    pub num_votes: u64,
    #[serde(rename = "Popularity", default)]
    pub popularity: f64,
    #[serde(rename = "Maintainer", default)]
    pub maintainer: Option<String>,
    /// Unix time the package was flagged out of date, if it is.
    #[serde(rename = "OutOfDate", default)]
    pub out_of_date: Option<i64>,
}

#[derive(Deserialize)]
struct Response {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    results: Vec<AurPackage>,
}

/// Parses an RPC response body. aurweb reports errors (too many
/// results, query too short) as HTTP 200 with `"type": "error"`, so
/// that has to be checked here rather than by status code.
pub fn parse_response(body: &str) -> anyhow::Result<Vec<AurPackage>> {
    let resp: Response =
        serde_json::from_str(body).map_err(|e| anyhow::anyhow!("malformed AUR response: {e}"))?;
    if resp.kind == "error" {
        anyhow::bail!(
            "AUR error: {}",
            resp.error.unwrap_or_else(|| "unknown".to_string())
        );
    }
    Ok(resp.results)
}

/// `{base}/rpc/v5/search/{query}?by=name-desc`, with the query
/// percent-encoded as a single path segment.
pub fn search_url(base: &str, query: &str) -> String {
    format!(
        "{}/rpc/v5/search/{}?by=name-desc",
        base.trim_end_matches('/'),
        percent_encode(query)
    )
}

/// `{base}/rpc/v5/info?arg[]=a&arg[]=b...`, with each package name
/// percent-encoded as one query value.
pub fn info_url(base: &str, names: &[String]) -> String {
    let mut url = format!("{}/rpc/v5/info", base.trim_end_matches('/'));
    for (i, name) in names.iter().enumerate() {
        url.push(if i == 0 { '?' } else { '&' });
        url.push_str("arg[]=");
        url.push_str(&percent_encode(name));
    }
    url
}

/// The AUR base URL, overridable with `PACPAD_AUR_URL` for tests and
/// mirrors.
pub fn base_url() -> String {
    std::env::var("PACPAD_AUR_URL")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| DEFAULT_BASE_URL.to_string())
}

fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// An agent with the 5 second timeout and the environment's proxy
/// settings (`HTTPS_PROXY` and friends), as the rest of pacpad uses.
pub fn default_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .build()
        .into()
}

/// One uncached search request.
pub fn fetch(agent: &ureq::Agent, base: &str, query: &str) -> anyhow::Result<String> {
    get_body(agent, &search_url(base, query))
}

/// One uncached info request for a single batch of package names.
pub fn fetch_info(
    agent: &ureq::Agent,
    base: &str,
    names: &[String],
) -> anyhow::Result<Vec<AurPackage>> {
    let body = get_body(agent, &info_url(base, names))?;
    parse_response(&body)
}

fn get_body(agent: &ureq::Agent, url: &str) -> anyhow::Result<String> {
    let mut resp = agent
        .get(url)
        .header("Accept", "application/json")
        .call()
        .map_err(|e| anyhow::anyhow!("AUR request failed: {e}"))?;
    let mut body = String::new();
    resp.body_mut()
        .as_reader()
        .take(MAX_BODY_BYTES)
        .read_to_string(&mut body)
        .map_err(|e| anyhow::anyhow!("reading AUR response: {e}"))?;
    Ok(body)
}

/// Raw response bodies on disk, one file per query, fresh for
/// [`CACHE_TTL`] by file mtime. Any cache problem is treated as a
/// miss -- like the package index cache, this is only an
/// optimization.
pub struct Cache {
    dir: PathBuf,
    ttl: Duration,
}

impl Cache {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Cache {
            dir: dir.into(),
            ttl: CACHE_TTL,
        }
    }

    #[cfg(test)]
    pub fn with_ttl(dir: impl Into<PathBuf>, ttl: Duration) -> Self {
        Cache {
            dir: dir.into(),
            ttl,
        }
    }

    fn path(&self, query: &str) -> PathBuf {
        self.dir.join(format!("search-{:016x}.json", fnv1a(query)))
    }

    pub fn get(&self, query: &str) -> Option<String> {
        let path = self.path(query);
        let age = SystemTime::now()
            .duration_since(std::fs::metadata(&path).ok()?.modified().ok()?)
            .unwrap_or_default();
        if age > self.ttl {
            return None;
        }
        std::fs::read_to_string(path).ok()
    }

    pub fn put(&self, query: &str, body: &str) {
        let _ = std::fs::create_dir_all(&self.dir);
        let _ = std::fs::write(self.path(query), body);
    }

    #[cfg(test)]
    pub fn dir(&self) -> &std::path::Path {
        &self.dir
    }
}

/// Stable across runs and platforms, unlike `DefaultHasher`, which is
/// what a cache file name needs.
fn fnv1a(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Cache first, then the network. Only successful, well-formed
/// responses are cached, so a transient error is retried next time.
pub fn search_cached(
    agent: &ureq::Agent,
    base: &str,
    cache: &Cache,
    query: &str,
) -> anyhow::Result<Vec<AurPackage>> {
    if let Some(body) = cache.get(query) {
        if let Ok(hits) = parse_response(&body) {
            return Ok(hits);
        }
    }
    let body = fetch(agent, base, query)?;
    let hits = parse_response(&body)?;
    cache.put(query, &body);
    Ok(hits)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    pub(crate) const SAMPLE: &str = include_str!("../../tests/fixtures/aur/search-yay.json");
    pub(crate) const INFO_SAMPLE: &str = include_str!("../../tests/fixtures/aur/info-batch.json");
    const SAMPLE_ERROR: &str = include_str!("../../tests/fixtures/aur/error-too-many.json");

    /// A one-thread HTTP stub on 127.0.0.1 that answers every request
    /// with `status` and `body` after `delay`, counting hits and
    /// remembering the last request line.
    pub(crate) struct Stub {
        pub base: String,
        pub hits: Arc<AtomicUsize>,
        pub last_request: Arc<std::sync::Mutex<String>>,
    }

    pub(crate) fn stub(status: u16, body: &'static str, delay: Duration) -> Stub {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let hits = Arc::new(AtomicUsize::new(0));
        let last_request = Arc::new(std::sync::Mutex::new(String::new()));
        let (h, l) = (hits.clone(), last_request.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                let _ = reader.read_line(&mut line);
                *l.lock().unwrap() = line.trim().to_string();
                loop {
                    let mut header = String::new();
                    if reader.read_line(&mut header).unwrap_or(0) <= 2 {
                        break;
                    }
                }
                h.fetch_add(1, Ordering::SeqCst);
                std::thread::sleep(delay);
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        Stub {
            base,
            hits,
            last_request,
        }
    }

    /// No proxy: the stub is on loopback, and the sandbox's proxy
    /// environment must not capture it.
    pub(crate) fn test_agent(timeout: Duration) -> ureq::Agent {
        ureq::Agent::config_builder()
            .timeout_global(Some(timeout))
            .proxy(None)
            .build()
            .into()
    }

    pub(crate) fn temp_cache(tag: &str) -> Cache {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "pacpad-aur-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        Cache::new(dir)
    }

    #[test]
    fn parses_a_saved_search_response() {
        let hits = parse_response(SAMPLE).unwrap();
        assert_eq!(hits.len(), 4);
        let yay = hits.iter().find(|p| p.name == "yay-bin").unwrap();
        assert_eq!(yay.version, "12.4.2-1");
        assert_eq!(yay.num_votes, 412);
        assert!((yay.popularity - 9.87).abs() < 1e-9);
        assert_eq!(yay.maintainer.as_deref(), Some("jguer"));
        assert_eq!(yay.out_of_date, None);

        // Null description/URL/maintainer and an out-of-date flag.
        let orphan = hits.iter().find(|p| p.name == "yay-git-orphan").unwrap();
        assert_eq!(orphan.description, None);
        assert_eq!(orphan.maintainer, None);
        assert_eq!(orphan.out_of_date, Some(1_700_000_000));
    }

    #[test]
    fn aurweb_error_responses_are_errors() {
        let err = parse_response(SAMPLE_ERROR).unwrap_err().to_string();
        assert!(err.contains("Too many package results"), "{err}");
        assert!(parse_response("<html>502</html>").is_err());
    }

    #[test]
    fn search_url_encodes_the_query_as_one_path_segment() {
        assert_eq!(
            search_url("https://aur.archlinux.org/", "yay"),
            "https://aur.archlinux.org/rpc/v5/search/yay?by=name-desc"
        );
        assert_eq!(
            search_url("http://x", "c++ lib/ä"),
            "http://x/rpc/v5/search/c%2B%2B%20lib%2F%C3%A4?by=name-desc"
        );
    }

    #[test]
    fn info_url_encodes_each_name_as_an_arg_parameter() {
        assert_eq!(
            info_url(
                "https://aur.archlinux.org/",
                &["yay-bin".into(), "c++".into()]
            ),
            "https://aur.archlinux.org/rpc/v5/info?arg[]=yay-bin&arg[]=c%2B%2B"
        );
    }

    #[test]
    fn fetch_info_queries_the_stub_server_and_parses_multiinfo() {
        let s = stub(200, INFO_SAMPLE, Duration::ZERO);
        let agent = test_agent(Duration::from_secs(5));
        let names = vec!["yay-bin".to_string(), "paru".to_string()];
        let hits = fetch_info(&agent, &s.base, &names).unwrap();
        assert_eq!(hits.len(), 3);
        assert_eq!(
            *s.last_request.lock().unwrap(),
            "GET /rpc/v5/info?arg[]=yay-bin&arg[]=paru HTTP/1.1"
        );
    }

    #[test]
    fn fetches_from_a_stub_server_and_caches_the_body() {
        let s = stub(200, SAMPLE, Duration::ZERO);
        let cache = temp_cache("ok");
        let agent = test_agent(Duration::from_secs(5));

        let hits = search_cached(&agent, &s.base, &cache, "yay").unwrap();
        assert_eq!(hits.len(), 4);
        assert_eq!(
            *s.last_request.lock().unwrap(),
            "GET /rpc/v5/search/yay?by=name-desc HTTP/1.1"
        );

        // Second call is served from disk.
        let again = search_cached(&agent, &s.base, &cache, "yay").unwrap();
        assert_eq!(again, hits);
        assert_eq!(s.hits.load(Ordering::SeqCst), 1);
        let _ = std::fs::remove_dir_all(cache.dir());
    }

    #[test]
    fn an_expired_cache_entry_goes_back_to_the_network() {
        let s = stub(200, SAMPLE, Duration::ZERO);
        let dir = temp_cache("ttl").dir().to_path_buf();
        let cache = Cache::with_ttl(&dir, Duration::ZERO);
        let agent = test_agent(Duration::from_secs(5));
        search_cached(&agent, &s.base, &cache, "yay").unwrap();
        std::thread::sleep(Duration::from_millis(20));
        search_cached(&agent, &s.base, &cache, "yay").unwrap();
        assert_eq!(s.hits.load(Ordering::SeqCst), 2);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_slow_server_times_out_instead_of_hanging() {
        let s = stub(200, SAMPLE, Duration::from_secs(3));
        let cache = temp_cache("slow");
        let agent = test_agent(Duration::from_millis(300));
        let started = std::time::Instant::now();
        let err = search_cached(&agent, &s.base, &cache, "yay").unwrap_err();
        assert!(started.elapsed() < Duration::from_secs(2), "{err}");
        assert!(cache.get("yay").is_none(), "failures are not cached");
    }

    #[test]
    fn http_errors_and_error_bodies_are_not_cached() {
        let s = stub(503, "unavailable", Duration::ZERO);
        let cache = temp_cache("503");
        let agent = test_agent(Duration::from_secs(5));
        assert!(search_cached(&agent, &s.base, &cache, "yay").is_err());
        assert!(cache.get("yay").is_none());

        let s = stub(200, SAMPLE_ERROR, Duration::ZERO);
        assert!(search_cached(&agent, &s.base, &cache, "y").is_err());
        assert!(cache.get("y").is_none());
    }

    #[test]
    fn a_closed_port_is_an_error() {
        let port = {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let agent = test_agent(Duration::from_secs(2));
        assert!(fetch(&agent, &format!("http://127.0.0.1:{port}"), "yay").is_err());
    }
}
