//! A port of pacman's `alpm_pkg_vercmp` (libalpm's `version.c`), so
//! "is the repo version newer than what's installed" gives the same
//! answer `pacman -Qu` would, without linking libalpm.
//!
//! A full version is `[epoch:]pkgver[-pkgrel]`. Epochs compare first
//! (missing means `0`), then `pkgver` segment by segment with
//! [`rpmvercmp`], then `pkgrel` -- but only when *both* sides have
//! one, so `1.5` and `1.5-1` compare equal, matching pacman.
//!
//! The one rule that surprises people: a trailing alpha segment sorts
//! *before* the bare release, so `1.0a < 1.0` and `1.0rc < 1.0`
//! (pre-releases). That's pacman's behaviour, kept here on purpose.

use std::cmp::Ordering;

/// Compares two full package versions the way `vercmp(8)` does.
pub fn vercmp(a: &str, b: &str) -> Ordering {
    if a == b {
        return Ordering::Equal;
    }
    let (e1, v1, r1) = parse_evr(a);
    let (e2, v2, r2) = parse_evr(b);

    let ord = rpmvercmp(e1, e2);
    if ord != Ordering::Equal {
        return ord;
    }
    let ord = rpmvercmp(v1, v2);
    if ord != Ordering::Equal {
        return ord;
    }
    match (r1, r2) {
        (Some(r1), Some(r2)) => rpmvercmp(r1, r2),
        _ => Ordering::Equal,
    }
}

/// Splits `[epoch:]version[-release]`. A missing or non-numeric epoch
/// prefix is treated as `"0"`, exactly as libalpm's `parseEVR` does.
fn parse_evr(evr: &str) -> (&str, &str, Option<&str>) {
    let digits = evr.bytes().take_while(u8::is_ascii_digit).count();
    let (epoch, rest) = if evr.as_bytes().get(digits) == Some(&b':') {
        let epoch = &evr[..digits];
        (
            if epoch.is_empty() { "0" } else { epoch },
            &evr[digits + 1..],
        )
    } else {
        ("0", evr)
    };
    match rest.rfind('-') {
        Some(i) => (epoch, &rest[..i], Some(&rest[i + 1..])),
        None => (epoch, rest, None),
    }
}

/// Segment-wise comparison of one version component: runs of digits
/// compare numerically, runs of letters lexically, a numeric segment
/// beats an alpha one, and separators (any non-alphanumeric run) only
/// matter by their length.
fn rpmvercmp(a: &str, b: &str) -> Ordering {
    if a == b {
        return Ordering::Equal;
    }
    let a = a.as_bytes();
    let b = b.as_bytes();
    // `one`/`two` are the scan positions; `p1`/`p2` mark the end of
    // the previous segment, so `one - p1` is the separator length.
    let (mut one, mut two) = (0usize, 0usize);
    let (mut p1, mut p2) = (0usize, 0usize);

    while one < a.len() && two < b.len() {
        while one < a.len() && !a[one].is_ascii_alphanumeric() {
            one += 1;
        }
        while two < b.len() && !b[two].is_ascii_alphanumeric() {
            two += 1;
        }
        if one >= a.len() || two >= b.len() {
            break;
        }
        if one - p1 != two - p2 {
            return if one - p1 < two - p2 {
                Ordering::Less
            } else {
                Ordering::Greater
            };
        }

        p1 = one;
        p2 = two;
        let isnum = a[p1].is_ascii_digit();
        if isnum {
            while p1 < a.len() && a[p1].is_ascii_digit() {
                p1 += 1;
            }
            while p2 < b.len() && b[p2].is_ascii_digit() {
                p2 += 1;
            }
        } else {
            while p1 < a.len() && a[p1].is_ascii_alphabetic() {
                p1 += 1;
            }
            while p2 < b.len() && b[p2].is_ascii_alphabetic() {
                p2 += 1;
            }
        }

        // `two == p2` means the segments are of different types
        // (numeric vs alpha); numeric wins.
        if two == p2 {
            return if isnum {
                Ordering::Greater
            } else {
                Ordering::Less
            };
        }

        let mut s1 = &a[one..p1];
        let mut s2 = &b[two..p2];
        if isnum {
            while s1.first() == Some(&b'0') {
                s1 = &s1[1..];
            }
            while s2.first() == Some(&b'0') {
                s2 = &s2[1..];
            }
            match s1.len().cmp(&s2.len()) {
                Ordering::Equal => {}
                other => return other,
            }
        }
        match s1.cmp(s2) {
            Ordering::Equal => {}
            other => return other,
        }

        one = p1;
        two = p2;
    }

    let one_done = one >= a.len();
    let two_done = two >= b.len();
    if one_done && two_done {
        return Ordering::Equal;
    }
    // A remaining alpha segment never beats an empty string; a
    // remaining numeric one always does.
    let one_alpha = !one_done && a[one].is_ascii_alphabetic();
    let two_alpha = !two_done && b[two].is_ascii_alphabetic();
    if (one_done && !two_alpha) || one_alpha {
        Ordering::Less
    } else {
        Ordering::Greater
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// pacman's own `test/util/vercmptest.sh` table. Every row is also
    /// checked reversed, as the upstream script does.
    const TABLE: &[(&str, &str, i32)] = &[
        // all similar length, no pkgrel
        ("1.5.0", "1.5.0", 0),
        ("1.5.1", "1.5.0", 1),
        // mixed length
        ("1.5.1", "1.5", 1),
        // with pkgrel, simple
        ("1.5.0-1", "1.5.0-1", 0),
        ("1.5.0-1", "1.5.0-2", -1),
        ("1.5.0-1", "1.5.1-1", -1),
        ("1.5.0-2", "1.5.1-1", -1),
        // with pkgrel, mixed lengths
        ("1.5-1", "1.5.1-1", -1),
        ("1.5-2", "1.5.1-1", -1),
        ("1.5-2", "1.5.1-2", -1),
        // mixed pkgrel inclusion
        ("1.5", "1.5-1", 0),
        ("1.5-1", "1.5", 0),
        ("1.1-1", "1.1", 0),
        ("1.0-1", "1.1", -1),
        ("1.1-1", "1.0", 1),
        // alphanumeric versions
        ("1.5b-1", "1.5-1", -1),
        ("1.5b", "1.5", -1),
        ("1.5b-1", "1.5", -1),
        ("1.5b", "1.5.1", -1),
        // from the manpage
        ("1.0a", "1.0alpha", -1),
        ("1.0alpha", "1.0b", -1),
        ("1.0b", "1.0beta", -1),
        ("1.0beta", "1.0rc", -1),
        ("1.0rc", "1.0", -1),
        // alpha-dotted versions
        ("1.5.a", "1.5", 1),
        ("1.5.b", "1.5.a", 1),
        ("1.5.1", "1.5.b", 1),
        // alpha dots and dashes
        ("1.5.b-1", "1.5.b", 0),
        ("1.5-1", "1.5.b", -1),
        // same/similar content, differing separators
        ("2.0", "2_0", 0),
        ("2.0_a", "2_0.a", 0),
        ("2.0a", "2.0.a", -1),
        ("2___a", "2_a", 1),
        // epoch included version comparisons
        ("0:1.0", "0:1.0", 0),
        ("0:1.0", "0:1.1", -1),
        ("1:1.0", "0:1.0", 1),
        ("1:1.0", "0:1.1", 1),
        ("1:1.0", "2:1.1", -1),
        // epoch + sometimes present pkgrel
        ("1:1.0", "0:1.0-1", 1),
        ("1:1.0-1", "0:1.1-1", 1),
        // epoch included on one version
        ("0:1.0", "1.0", 0),
        ("0:1.0", "1.1", -1),
        ("0:1.1", "1.0", 1),
        ("1:1.0", "1.0", 1),
        ("1:1.0", "1.1", 1),
        ("1:1.1", "1.1", 1),
        // leading zeros and long numeric segments
        ("1.010", "1.10", 0),
        ("1.0.20250101", "1.0.9", 1),
        ("2:1.0", "1:2.0", 1),
        ("1:1.0", "2.0", 1),
    ];

    fn as_ord(n: i32) -> Ordering {
        n.cmp(&0)
    }

    #[test]
    fn matches_pacmans_vercmp_test_table_both_ways() {
        for &(a, b, want) in TABLE {
            assert_eq!(vercmp(a, b), as_ord(want), "vercmp({a:?}, {b:?})");
            assert_eq!(
                vercmp(b, a),
                as_ord(-want),
                "vercmp({b:?}, {a:?}) (reversed)"
            );
        }
    }

    #[test]
    fn pre_release_suffix_sorts_before_the_release() {
        // Easy to get backwards: pacman treats 1.0a as *older* than 1.0.
        assert_eq!(vercmp("1.0a", "1.0"), Ordering::Less);
        assert_eq!(vercmp("1.0", "1.0a"), Ordering::Greater);
    }

    #[test]
    fn pkgrel_bump_is_newer() {
        assert_eq!(vercmp("1.0-1", "1.0-2"), Ordering::Less);
        assert_eq!(vercmp("15.2.0-1", "15.2.0-2"), Ordering::Less);
    }

    #[test]
    fn parse_evr_splits_epoch_version_release() {
        assert_eq!(parse_evr("1:2.3-4"), ("1", "2.3", Some("4")));
        assert_eq!(parse_evr("2.3-4"), ("0", "2.3", Some("4")));
        assert_eq!(parse_evr("2.3"), ("0", "2.3", None));
        assert_eq!(parse_evr(":2.3"), ("0", "2.3", None));
        assert_eq!(parse_evr("1.2-rc1-3"), ("0", "1.2-rc1", Some("3")));
    }

    #[test]
    fn odd_inputs_do_not_panic() {
        for (a, b) in [("", ""), ("", "1"), ("-", "1"), (":", ":"), ("é1", "1é")] {
            let _ = vercmp(a, b);
            let _ = vercmp(b, a);
        }
    }
}
