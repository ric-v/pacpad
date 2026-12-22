//! Matches common pacman/AUR error output and returns concise recovery hints.

/// A concise one-line recovery hint matched against command output.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecoveryHint {
    pub pattern: &'static str,
    pub message: &'static str,
}

#[allow(dead_code)]
const RULES: &[RecoveryHint] = &[
    RecoveryHint {
        pattern: "/var/lib/pacman/db.lck",
        message: "Wait for any running pacman process to finish, or remove stale /var/lib/pacman/db.lck.",
    },
    RecoveryHint {
        pattern: "invalid or corrupted package (PGP signature)",
        message: "Refresh keyring with `sudo pacman -Sy archlinux-keyring` and retry.",
    },
    RecoveryHint {
        pattern: "unknown trust",
        message: "Update signing keys with `sudo pacman -Sy archlinux-keyring` (or `pacman-key --refresh-keys`).",
    },
    RecoveryHint {
        pattern: "failed retrieving file",
        message: "Sync databases with `pacman -Sy` or refresh your mirrorlist.",
    },
    RecoveryHint {
        pattern: "not enough free disk space",
        message: "Free space or prune old package archives with `paccache -r` / `pacman -Sc`.",
    },
    RecoveryHint {
        pattern: "exists in filesystem",
        message: "Check which package owns the conflicting file (`pacman -Qo <path>`) before using --overwrite.",
    },
    RecoveryHint {
        pattern: "error while loading shared libraries",
        message: "Avoid partial upgrades; run a full system upgrade (`sudo pacman -Syu`) and rebuild AUR packages.",
    },
    RecoveryHint {
        pattern: "cannot open shared object file",
        message: "Possible partial upgrade or stale AUR package; run `sudo pacman -Syu` and rebuild.",
    },
    RecoveryHint {
        pattern: "breaks dependency",
        message: "Run a full upgrade (`sudo pacman -Syu`) or check blocking packages with `pacman -Qi`.",
    },
];

/// Inspects `output` for known pacman/AUR error patterns and returns
/// deduplicated one-line recovery hints in rule order.
#[allow(dead_code)]
pub fn diagnose(output: &str) -> Vec<RecoveryHint> {
    if output.is_empty() {
        return Vec::new();
    }
    let lowered = output.to_ascii_lowercase();
    let mut hints = Vec::new();
    for rule in RULES {
        if lowered.contains(&rule.pattern.to_ascii_lowercase()) && !hints.contains(rule) {
            hints.push(*rule);
        }
    }
    hints
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_output_returns_empty() {
        assert!(diagnose("").is_empty());
        assert!(diagnose(":: Starting full system upgrade...\n there is nothing to do\n").is_empty());
    }

    #[test]
    fn matches_each_hint_category() {
        let cases = [
            ("error: failed to init transaction (unable to lock database)\n  could not lock database: /var/lib/pacman/db.lck", "/var/lib/pacman/db.lck"),
            ("error: foo: signature from \"Dev\" is invalid\nerror: failed to commit transaction (invalid or corrupted package (PGP signature))", "invalid or corrupted package (PGP signature)"),
            ("error: bar: signature from \"Dev\" is unknown trust", "unknown trust"),
            ("error: failed retrieving file 'core.db' from mirror.example.com : The requested URL returned error: 404", "failed retrieving file"),
            ("error: Partition / too full: not enough free disk space", "not enough free disk space"),
            ("foo: /usr/bin/foo exists in filesystem", "exists in filesystem"),
            ("app: error while loading shared libraries: libfoo.so.1: cannot open shared object file", "error while loading shared libraries"),
            ("error: installing foo breaks dependency 'foo=1.0' required by bar", "breaks dependency"),
        ];

        for (output, expected_pattern) in cases {
            let hints = diagnose(output);
            assert!(
                hints.iter().any(|h| h.pattern == expected_pattern),
                "expected pattern {expected_pattern:?} for output {output:?}, got {hints:?}"
            );
        }
    }

    #[test]
    fn deduplicates_repeated_patterns() {
        let output = "\
error: failed retrieving file 'a.db' from m1
error: failed retrieving file 'b.db' from m2
error: failed retrieving file 'c.db' from m3
";
        let hints = diagnose(output);
        assert_eq!(hints.len(), 1);
        assert_eq!(hints[0].pattern, "failed retrieving file");
    }
}
