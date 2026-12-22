//! Arch Linux News RSS feed parser, fetcher, and JSON cache helpers.

use std::io::Read;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Official Arch Linux news RSS feed URL.
pub const FEED_URL: &str = "https://archlinux.org/feeds/news/";

/// Hard cap on the fetched RSS XML body (2 MiB).
const MAX_FEED_BYTES: usize = 2 * 1024 * 1024;

/// A single entry from the Arch Linux News RSS feed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewsItem {
    pub title: String,
    pub link: String,
    pub pub_date: String,
    pub summary: String,
}

/// Parses an Arch Linux News RSS XML document into [`NewsItem`] entries.
///
/// Uses lightweight string scanning (no XML crate dependency) to extract
/// `<item>` blocks and their `<title>`, `<link>`, `<pubDate>`, and
/// `<description>` elements. HTML tags are stripped from summaries and
/// basic XML/HTML entities are decoded.
pub fn parse_rss(xml: &str) -> Vec<NewsItem> {
    let mut items = Vec::new();
    let mut rest = xml;

    while let Some(item_start) = find_open_tag(rest, "item") {
        let after_open = &rest[item_start..];
        let Some(content_end) = after_open.find("</item>") else {
            break;
        };
        let block = &after_open[..content_end];
        rest = &after_open[content_end + "</item>".len()..];

        let title = extract_tag(block, "title")
            .map(|s| decode_entities(&s).trim().to_string())
            .unwrap_or_default();
        let link = extract_tag(block, "link")
            .map(|s| decode_entities(&s).trim().to_string())
            .unwrap_or_default();
        let pub_date = extract_tag(block, "pubDate")
            .map(|s| decode_entities(&s).trim().to_string())
            .unwrap_or_default();
        let raw_summary = extract_tag(block, "description").unwrap_or_default();
        let summary = clean_summary(&raw_summary);

        if !title.is_empty() || !link.is_empty() {
            items.push(NewsItem {
                title,
                link,
                pub_date,
                summary,
            });
        }
    }

    items
}

/// Fetches the latest Arch Linux news items, truncated to `limit`.
pub fn fetch_latest(limit: usize) -> anyhow::Result<Vec<NewsItem>> {
    let mut response = ureq::get(FEED_URL)
        .call()
        .map_err(|e| anyhow::anyhow!("fetching {FEED_URL}: {e}"))?;
    let mut bytes = Vec::new();
    response
        .body_mut()
        .as_reader()
        .take(MAX_FEED_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| anyhow::anyhow!("reading response body from {FEED_URL}: {e}"))?;
    if bytes.len() > MAX_FEED_BYTES {
        anyhow::bail!("{FEED_URL}: response exceeded {MAX_FEED_BYTES} bytes");
    }
    let xml = String::from_utf8_lossy(&bytes);
    let mut items = parse_rss(&xml);
    items.truncate(limit);
    Ok(items)
}

/// Loads cached news items from `cache_path` if the file exists, is
/// valid JSON, and its modification time is within `max_age`.
pub fn load_cached(cache_path: &Path, max_age: Duration) -> Option<Vec<NewsItem>> {
    let metadata = std::fs::metadata(cache_path).ok()?;
    let modified = metadata.modified().ok()?;
    let age = modified.elapsed().ok()?;
    if age > max_age {
        return None;
    }
    let content = std::fs::read_to_string(cache_path).ok()?;
    serde_json::from_str(&content).ok()
}

/// Writes `items` as JSON to `cache_path`, creating parent directories
/// if they don't already exist.
pub fn save_cache(cache_path: &Path, items: &[NewsItem]) -> anyhow::Result<()> {
    if let Some(parent) = cache_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let json = serde_json::to_string_pretty(items)?;
    std::fs::write(cache_path, json)?;
    Ok(())
}

/// Finds the byte offset right after `<tag ...>` (matching tag name boundary).
fn find_open_tag(haystack: &str, tag: &str) -> Option<usize> {
    let needle = format!("<{tag}");
    let mut offset = 0;
    while let Some(rel) = haystack[offset..].find(&needle) {
        let pos = offset + rel;
        let after_name = pos + needle.len();
        let next_char = haystack[after_name..].chars().next();
        if matches!(next_char, Some('>') | Some(' ') | Some('\t') | Some('\n') | Some('\r')) {
            if let Some(close_rel) = haystack[after_name..].find('>') {
                return Some(after_name + close_rel + 1);
            }
            return None;
        }
        offset = after_name;
    }
    None
}

fn extract_tag(block: &str, tag: &str) -> Option<String> {
    let start = find_open_tag(block, tag)?;
    let close = format!("</{tag}>");
    let end_rel = block[start..].find(&close)?;
    let inner = block[start..start + end_rel].trim();
    if let Some(cdata) = inner
        .strip_prefix("<![CDATA[")
        .and_then(|s| s.strip_suffix("]]>"))
    {
        Some(cdata.to_string())
    } else {
        Some(inner.to_string())
    }
}

fn clean_summary(raw: &str) -> String {
    let decoded = decode_entities(raw);
    let stripped = strip_html_tags(&decoded);
    let normalized = stripped.split_whitespace().collect::<Vec<_>>().join(" ");
    normalized
}

fn strip_html_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                if in_tag {
                    in_tag = false;
                    out.push(' ');
                } else {
                    out.push('>');
                }
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

fn decode_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0;

    while i < input.len() {
        let rest = &input[i..];
        let Some(ch) = rest.chars().next() else {
            break;
        };
        if ch != '&' {
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }
        let Some(semi) = rest.find(';') else {
            out.push('&');
            i += 1;
            continue;
        };
        let entity = &rest[1..semi];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" | "#39" => Some('\''),
            "nbsp" => Some(' '),
            _ => decode_numeric_entity(entity),
        };
        if let Some(c) = decoded {
            out.push(c);
            i += semi + 1;
        } else {
            out.push('&');
            i += 1;
        }
    }

    out
}

fn decode_numeric_entity(entity: &str) -> Option<char> {
    if let Some(hex) = entity
        .strip_prefix("#x")
        .or_else(|| entity.strip_prefix("#X"))
    {
        u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
    } else if let Some(dec) = entity.strip_prefix('#') {
        dec.parse::<u32>().ok().and_then(char::from_u32)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn temp_cache_path(label: &str) -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "pacpad-news-test-{}-{}-{}.json",
            std::process::id(),
            label,
            id
        ))
    }

    #[test]
    fn parses_rss_items_with_entities_and_html() {
        let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<rss version="2.0">
  <channel>
    <title>Arch Linux: Recent news updates</title>
    <item>
      <title>Manual intervention required for &quot;foo&quot; &amp; bar</title>
      <link>https://archlinux.org/news/foo-bar/</link>
      <pubDate>Mon, 01 Jan 2026 12:00:00 +0000</pubDate>
      <description>&lt;p&gt;Run &lt;code&gt;pacman -Syu&lt;/code&gt; after removing &#39;old&#39;.&lt;/p&gt;</description>
    </item>
    <item>
      <title><![CDATA[Second <update>]]></title>
      <link>https://archlinux.org/news/second/</link>
      <pubDate>Tue, 02 Jan 2026 12:00:00 +0000</pubDate>
      <description><![CDATA[<p>Details here &nbsp; with   spaces.</p>]]></description>
    </item>
  </channel>
</rss>"#;

        let items = parse_rss(xml);
        assert_eq!(items.len(), 2);
        assert_eq!(
            items[0],
            NewsItem {
                title: r#"Manual intervention required for "foo" & bar"#.to_string(),
                link: "https://archlinux.org/news/foo-bar/".to_string(),
                pub_date: "Mon, 01 Jan 2026 12:00:00 +0000".to_string(),
                summary: "Run pacman -Syu after removing 'old'.".to_string(),
            }
        );
        assert_eq!(items[1].title, "Second <update>");
        assert_eq!(items[1].link, "https://archlinux.org/news/second/");
        assert_eq!(items[1].summary, "Details here with spaces.");
    }

    #[test]
    fn parse_rss_handles_empty_or_malformed_input() {
        assert!(parse_rss("").is_empty());
        assert!(parse_rss("<rss><channel><item><title>unclosed").is_empty());
    }

    #[test]
    fn cache_roundtrip_and_expiry() {
        let path = temp_cache_path("roundtrip");
        let _ = std::fs::remove_file(&path);

        assert!(load_cached(&path, Duration::from_secs(60)).is_none());

        let items = vec![NewsItem {
            title: "Test news".to_string(),
            link: "https://archlinux.org/news/test/".to_string(),
            pub_date: "Wed, 03 Jan 2026 00:00:00 +0000".to_string(),
            summary: "Summary text".to_string(),
        }];

        save_cache(&path, &items).expect("save_cache should succeed");
        let loaded = load_cached(&path, Duration::from_secs(60)).expect("cache should be fresh");
        assert_eq!(loaded, items);

        // Zero max_age forces expiry on any real file age > 0 ns.
        std::thread::sleep(Duration::from_millis(5));
        assert!(load_cached(&path, Duration::ZERO).is_none());

        let _ = std::fs::remove_file(&path);
    }
}
