//! The right-hand detail pane shared by the Installed and Search
//! tabs: name/version/repo, description, a meta table, and the
//! dependency list -- mirroring the design canvas's detail pane.

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};
use ratatui::Frame;

use super::theme;
use crate::alpm::index::PackageEntry;
use crate::alpm::InstallReason;
use crate::time::unix_to_ymd as format_date;

pub fn render(frame: &mut Frame, area: Rect, entry: Option<&PackageEntry>) {
    let block = Block::default()
        .borders(Borders::LEFT)
        .border_style(Style::default().fg(theme::border()));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let Some(entry) = entry else {
        frame.render_widget(
            Paragraph::new(Line::styled(
                "  (nothing selected)",
                Style::default().fg(theme::fg_faint()),
            )),
            inner,
        );
        return;
    };

    let mut lines: Vec<Line> = Vec::new();

    let mut header = vec![Span::styled(
        format!(" {}", entry.name),
        Style::default()
            .fg(theme::fg())
            .add_modifier(Modifier::BOLD),
    )];
    if let Some(v) = entry.version() {
        header.push(Span::raw(" "));
        header.push(Span::styled(
            v.to_string(),
            Style::default().fg(theme::fg_dim()),
        ));
    }
    lines.push(Line::from(header));

    let repo_tag = match entry.repo() {
        Some(r) => format!(" [{r}]"),
        None if entry.is_foreign() => " [aur]".to_string(),
        None => String::new(),
    };
    if !repo_tag.is_empty() {
        let color = if entry.is_foreign() {
            theme::amber()
        } else {
            theme::fg_faint()
        };
        lines.push(Line::styled(repo_tag, Style::default().fg(color)));
    }

    lines.push(Line::default());
    let desc = entry.description();
    if !desc.is_empty() {
        lines.push(Line::styled(
            format!(" {desc}"),
            Style::default().fg(theme::fg_dim()),
        ));
        lines.push(Line::default());
    }

    let size = installed_or_download_size(entry);
    meta_row(&mut lines, "SIZE", &format_size(size));
    lines.push(Line::from(vec![
        Span::raw(format!(" {:<14}", "")),
        Span::styled(
            super::glyphs::power_pellet().repeat(size_pellets(size)),
            Style::default().fg(theme::amber()),
        ),
        Span::styled(
            super::glyphs::pellet().repeat(SIZE_BAR - size_pellets(size)),
            Style::default().fg(theme::fg_faint()),
        ),
    ]));
    if let Some(local) = &entry.local {
        if !local.license.is_empty() {
            meta_row(&mut lines, "LICENSE", &local.license.join(", "));
        }
        if let Some(date) = local.install_date {
            meta_row(&mut lines, "INSTALLED", &format_date(date));
        }
        let (reason_text, reason_color) = match local.reason {
            InstallReason::Explicit => ("Explicit", theme::green()),
            InstallReason::Dependency => ("Dependency", theme::fg_dim()),
        };
        meta_row_colored(&mut lines, "REASON", reason_text, reason_color);
    }
    if let Some(url) = entry
        .local
        .as_ref()
        .and_then(|l| l.url.as_deref())
        .or_else(|| entry.sync.as_ref().and_then(|s| s.url.as_deref()))
    {
        meta_row_colored(&mut lines, "UPSTREAM", url, theme::accent());
    }

    let depends: &[String] = entry
        .local
        .as_ref()
        .map(|l| l.depends.as_slice())
        .or_else(|| entry.sync.as_ref().map(|s| s.depends.as_slice()))
        .unwrap_or(&[]);
    if !depends.is_empty() {
        lines.push(Line::default());
        lines.push(Line::styled(
            " DEPENDENCIES",
            Style::default().fg(theme::fg_faint()),
        ));
        lines.push(Line::styled(
            format!(" {}", depends.join(" · ")),
            Style::default().fg(theme::fg_dim()),
        ));
    }

    let optdepends: &[String] = entry
        .local
        .as_ref()
        .map(|l| l.optdepends.as_slice())
        .or_else(|| entry.sync.as_ref().map(|s| s.optdepends.as_slice()))
        .unwrap_or(&[]);
    if !optdepends.is_empty() {
        lines.push(Line::default());
        lines.push(Line::styled(
            " OPTIONAL DEPENDS",
            Style::default().fg(theme::fg_faint()),
        ));
        for dep in optdepends {
            lines.push(Line::styled(
                format!(" {dep}"),
                Style::default().fg(theme::fg_dim()),
            ));
        }
    }

    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
}

/// Detail pane for an AUR search hit: there's no local or sync record
/// for it, only what the AUR RPC returned.
pub fn render_aur(frame: &mut Frame, area: Rect, pkg: &crate::aur::rpc::AurPackage) {
    let block = Block::default()
        .borders(Borders::LEFT)
        .border_style(Style::default().fg(theme::border()));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let mut lines: Vec<Line> = vec![
        Line::from(vec![
            Span::styled(
                format!(" {}", pkg.name),
                Style::default()
                    .fg(theme::fg())
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw(" "),
            Span::styled(pkg.version.clone(), Style::default().fg(theme::fg_dim())),
        ]),
        Line::styled(" [aur]", Style::default().fg(theme::amber())),
        Line::default(),
    ];
    if let Some(desc) = pkg.description.as_deref().filter(|d| !d.is_empty()) {
        lines.push(Line::styled(
            format!(" {desc}"),
            Style::default().fg(theme::fg_dim()),
        ));
        lines.push(Line::default());
    }
    meta_row(&mut lines, "VOTES", &pkg.num_votes.to_string());
    meta_row(&mut lines, "POPULARITY", &format!("{:.2}", pkg.popularity));
    match pkg.maintainer.as_deref() {
        Some(m) => meta_row(&mut lines, "MAINTAINER", m),
        None => meta_row_colored(&mut lines, "MAINTAINER", "orphaned", theme::amber()),
    }
    if let Some(when) = pkg.out_of_date {
        meta_row_colored(
            &mut lines,
            "OUT OF DATE",
            &format!("since {}", format_date(when)),
            theme::red(),
        );
    }
    if let Some(url) = pkg.url.as_deref() {
        meta_row_colored(&mut lines, "UPSTREAM", url, theme::accent());
    }
    lines.push(Line::default());
    lines.push(Line::styled(
        " Built from source by your AUR helper. Review the PKGBUILD.",
        Style::default().fg(theme::fg_faint()),
    ));

    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
}

/// The Apps tab's detail pane: same visual language as [`render`]
/// (name/badge header, a meta table, a bordered command block) but for
/// a pacpad-managed launcher rather than a package.
pub fn render_managed_entry(
    frame: &mut Frame,
    area: Rect,
    entry: Option<&crate::launcher::entry::ManagedEntry>,
) {
    let block = Block::default()
        .borders(Borders::LEFT)
        .border_style(Style::default().fg(theme::border()));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let Some(entry) = entry else {
        frame.render_widget(
            Paragraph::new(Line::styled(
                "  (nothing selected)",
                Style::default().fg(theme::fg_faint()),
            )),
            inner,
        );
        return;
    };

    use crate::launcher::entry::Kind;

    let mut lines: Vec<Line> = Vec::new();

    let kind_badge = match entry.kind {
        Kind::Webapp => "[webapp]",
        Kind::Tui => "[tui]",
    };
    lines.push(Line::from(vec![
        Span::styled(
            format!(" {}", entry.name),
            Style::default()
                .fg(theme::fg())
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" "),
        Span::styled(kind_badge, Style::default().fg(theme::fg_faint())),
    ]));

    if let Some(url) = &entry.url {
        lines.push(Line::styled(
            format!(" {url}"),
            Style::default().fg(theme::fg_faint()),
        ));
    } else if let Some(command) = &entry.command {
        lines.push(Line::styled(
            format!(" {command}"),
            Style::default().fg(theme::fg_faint()),
        ));
    }

    lines.push(Line::default());
    meta_row(
        &mut lines,
        "WINDOW CLASS",
        entry.window_class.as_deref().unwrap_or("—"),
    );
    if entry.source == crate::launcher::entry::Source::Omarchy {
        meta_row(&mut lines, "MANAGED BY", "Omarchy");
    }
    if let Some(created) = entry.created.as_deref().and_then(|s| s.split('T').next()) {
        meta_row(&mut lines, "CREATED", created);
    }

    lines.push(Line::default());
    lines.push(Line::styled(
        " LAUNCH COMMAND",
        Style::default().fg(theme::fg_faint()),
    ));
    lines.push(Line::styled(
        format!(" {}", entry.exec),
        Style::default().fg(theme::fg_dim()),
    ));

    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
}

fn meta_row(lines: &mut Vec<Line<'static>>, label: &str, value: &str) {
    meta_row_colored(lines, label, value, theme::fg());
}

fn meta_row_colored(
    lines: &mut Vec<Line<'static>>,
    label: &str,
    value: &str,
    color: ratatui::style::Color,
) {
    // Width 14 covers the longest label used anywhere this renders
    // (`WINDOW CLASS`, 12 chars) with room for a visible gap -- this
    // was caught live: `{label:<10}` on a 12-char label doesn't
    // truncate, it just skips padding entirely, so the value ran
    // straight into the label with no space (`WINDOW CLASSpacpad-...`).
    lines.push(Line::from(vec![
        Span::styled(
            format!(" {label:<14}"),
            Style::default().fg(theme::fg_faint()),
        ),
        Span::styled(value.to_string(), Style::default().fg(color)),
    ]));
}

fn installed_or_download_size(entry: &PackageEntry) -> u64 {
    entry
        .local
        .as_ref()
        .map(|l| l.installed_size)
        .or_else(|| entry.sync.as_ref().map(|s| s.installed_size))
        .unwrap_or(0)
}

/// Cells in the detail pane's size bar.
const SIZE_BAR: usize = 10;

/// Filled cells of the size bar, on a log scale from 10 KiB (none) to
/// 1 GiB (full): package sizes span five orders of magnitude, and a
/// linear bar would show every package but the giants as empty.
fn size_pellets(bytes: u64) -> usize {
    if bytes == 0 {
        return 0;
    }
    let lo = (10.0f64 * 1024.0).log10();
    let hi = (1024.0f64 * 1024.0 * 1024.0).log10();
    let t = (((bytes as f64).log10() - lo) / (hi - lo)).clamp(0.0, 1.0);
    ((t * SIZE_BAR as f64).round() as usize).clamp(1, SIZE_BAR)
}

pub(crate) fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut size = bytes as f64;
    let mut unit = 0;
    while size >= 1024.0 && unit < UNITS.len() - 1 {
        size /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} {}", UNITS[0])
    } else {
        format!("{size:.1} {}", UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_bar_is_logarithmic_and_bounded() {
        assert_eq!(size_pellets(0), 0);
        assert_eq!(size_pellets(512), 1, "anything installed shows a pellet");
        assert_eq!(size_pellets(4 * 1024 * 1024 * 1024), SIZE_BAR);
        assert!(size_pellets(5_000_000) > size_pellets(50_000));
        assert!(size_pellets(500_000_000) > size_pellets(5_000_000));
    }

    #[test]
    fn format_size_scales_units() {
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(4_900_000), "4.7 MB");
        assert_eq!(format_size(142_000_000), "135.4 MB");
    }
}
