//! Pure AUR-update detection plus the batched RPC v5 info query that
//! feeds it. Installed foreign packages are looked up on the AUR and
//! compared with `alpm::vercmp`, so a locally newer build is never
//! reported as an update.

use std::cmp::Ordering;
use std::collections::HashMap;

use crate::alpm::vercmp::vercmp;
use crate::aur::rpc::{self, AurPackage};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AurUpdate {
    pub name: String,
    pub installed: String,
    pub available: String,
}

/// Compares installed `(name, version)` pairs against AUR info
/// results, returning strictly newer AUR versions sorted by name.
pub fn updates_from_info(installed: &[(String, String)], info: &[AurPackage]) -> Vec<AurUpdate> {
    let by_name: HashMap<&str, &str> = installed
        .iter()
        .map(|(n, v)| (n.as_str(), v.as_str()))
        .collect();
    let mut updates: Vec<AurUpdate> = info
        .iter()
        .filter_map(|pkg| {
            let current = *by_name.get(pkg.name.as_str())?;
            (vercmp(&pkg.version, current) == Ordering::Greater).then(|| AurUpdate {
                name: pkg.name.clone(),
                installed: current.to_string(),
                available: pkg.version.clone(),
            })
        })
        .collect();
    updates.sort_by(|a, b| a.name.cmp(&b.name));
    updates
}

/// Splits package names into request-sized batches (at most
/// [`rpc::INFO_BATCH_SIZE`] names per info request).
pub fn batch_names(names: &[String]) -> Vec<&[String]> {
    names.chunks(rpc::INFO_BATCH_SIZE).collect()
}

pub fn fetch_updates(
    agent: &ureq::Agent,
    base: &str,
    installed: &[(String, String)],
) -> anyhow::Result<Vec<AurUpdate>> {
    let names: Vec<String> = installed.iter().map(|(name, _)| name.clone()).collect();
    let mut info = Vec::new();
    for batch in batch_names(&names) {
        info.extend(rpc::fetch_info(agent, base, batch)?);
    }
    Ok(updates_from_info(installed, &info))
}

#[cfg(test)]
mod tests {
    use super::*;

    const INFO_SAMPLE: &str = include_str!("../../tests/fixtures/aur/info-batch.json");

    fn installed(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(n, v)| ((*n).to_string(), (*v).to_string()))
            .collect()
    }

    #[test]
    fn compares_versions_with_vercmp_not_string_inequality() {
        let info = rpc::parse_response(INFO_SAMPLE).unwrap();
        let updates = updates_from_info(
            &installed(&[
                ("yay-bin", "12.4.2-1"), // 12.5.0-1 is newer
                ("yay", "12.5.0-1"),     // equal
                ("paru", "2.0.5-1"),     // local is newer
                ("ghost", "1.0-1"),      // absent from AUR results
            ]),
            &info,
        );
        assert_eq!(
            updates,
            vec![AurUpdate {
                name: "yay-bin".into(),
                installed: "12.4.2-1".into(),
                available: "12.5.0-1".into(),
            }]
        );
    }

    #[test]
    fn update_versions_are_sorted_by_name() {
        let info = rpc::parse_response(INFO_SAMPLE).unwrap();
        let updates = updates_from_info(
            &installed(&[("yay-bin", "12.0-1"), ("paru", "2.0-1")]),
            &info,
        );
        let names: Vec<&str> = updates.iter().map(|u| u.name.as_str()).collect();
        assert_eq!(names, vec!["paru", "yay-bin"]);
    }

    #[test]
    fn names_are_batched_at_the_rpc_limit() {
        let names: Vec<String> = (0..rpc::INFO_BATCH_SIZE * 2 + 1)
            .map(|i| format!("pkg{i}"))
            .collect();
        let batches = batch_names(&names);
        assert_eq!(batches.len(), 3);
        assert_eq!(batches[0].len(), rpc::INFO_BATCH_SIZE);
        assert_eq!(batches[1].len(), rpc::INFO_BATCH_SIZE);
        assert_eq!(batches[2].len(), 1);
        assert_eq!(batches.concat(), names);
    }
}
