//! Everything AUR-specific: detecting which helper to delegate
//! installs to (`helper`), searching the AUR's web API (`rpc`), and
//! running those searches off the UI thread (`worker`).
//!
//! txn/plan.rs, app::actions, and launcher::webapp/tuiapp still treat
//! "an AUR helper" as an opaque `Option<&str>` binary name they
//! delegate to -- pacpad never builds AUR packages itself.

pub mod helper;
pub mod rpc;
pub mod updates;
pub mod worker;
