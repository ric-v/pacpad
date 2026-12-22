//! Curated starter package bundles for common Arch Linux setups.

/// A named collection of official repository packages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bundle {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub packages: &'static [&'static str],
}

const BUNDLES: &[Bundle] = &[
    Bundle {
        id: "dev",
        name: "Development",
        description: "Core build tools, editor, search, and terminal utilities.",
        packages: &[
            "git",
            "base-devel",
            "neovim",
            "ripgrep",
            "fd",
            "fzf",
            "jq",
            "tmux",
        ],
    },
    Bundle {
        id: "fonts",
        name: "Fonts",
        description: "Broad Unicode, CJK, emoji, and monospace Nerd Font coverage.",
        packages: &[
            "noto-fonts",
            "noto-fonts-cjk",
            "noto-fonts-emoji",
            "ttf-jetbrains-mono-nerd",
            "ttf-liberation",
        ],
    },
    Bundle {
        id: "media",
        name: "Media",
        description: "Video/audio playback, transcoding, image tools, and codecs.",
        packages: &[
            "mpv",
            "ffmpeg",
            "yt-dlp",
            "imagemagick",
            "gst-plugins-good",
            "gst-plugins-bad",
        ],
    },
    Bundle {
        id: "bluetooth-audio",
        name: "Bluetooth & Audio",
        description: "PipeWire audio stack with WirePlumber and Bluetooth tooling.",
        packages: &[
            "pipewire",
            "pipewire-pulse",
            "pipewire-alsa",
            "wireplumber",
            "bluez",
            "bluez-utils",
            "bluetui",
        ],
    },
    Bundle {
        id: "networking",
        name: "Networking",
        description: "Connection management, SSH, DNS, diagnostics, and WireGuard.",
        packages: &[
            "networkmanager",
            "openssh",
            "curl",
            "wget",
            "bind",
            "nmap",
            "mtr",
            "wireguard-tools",
        ],
    },
    Bundle {
        id: "containers",
        name: "Containers",
        description: "Docker and rootless Podman container runtimes and build tools.",
        packages: &[
            "docker",
            "docker-compose",
            "podman",
            "buildah",
            "lazydocker",
        ],
    },
];

/// Returns all curated starter bundles.
pub fn all() -> &'static [Bundle] {
    BUNDLES
}

/// Looks up a starter bundle by its exact `id`.
pub fn find(id: &str) -> Option<&'static Bundle> {
    BUNDLES.iter().find(|bundle| bundle.id == id)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn contains_six_expected_bundles_with_unique_ids() {
        let bundles = all();
        assert_eq!(bundles.len(), 6);

        let mut seen = HashSet::new();
        for bundle in bundles {
            assert!(seen.insert(bundle.id), "duplicate bundle id: {}", bundle.id);
        }

        for expected in [
            "dev",
            "fonts",
            "media",
            "bluetooth-audio",
            "networking",
            "containers",
        ] {
            assert!(seen.contains(expected), "missing bundle: {expected}");
        }
    }

    #[test]
    fn every_bundle_has_metadata_and_non_empty_unique_packages() {
        for bundle in all() {
            assert!(!bundle.name.is_empty(), "empty name for {}", bundle.id);
            assert!(
                !bundle.description.is_empty(),
                "empty description for {}",
                bundle.id
            );
            assert!(
                !bundle.packages.is_empty(),
                "empty package list for {}",
                bundle.id
            );

            let mut seen = HashSet::new();
            for pkg in bundle.packages {
                assert!(!pkg.is_empty(), "empty package entry in {}", bundle.id);
                assert!(
                    seen.insert(*pkg),
                    "duplicate package {pkg} in bundle {}",
                    bundle.id
                );
            }
        }
    }

    #[test]
    fn find_returns_matching_bundle_or_none() {
        let dev = find("dev").expect("dev bundle should exist");
        assert_eq!(dev.id, "dev");
        assert!(dev.packages.contains(&"git"));

        assert!(find("nonexistent-bundle").is_none());
    }
}
