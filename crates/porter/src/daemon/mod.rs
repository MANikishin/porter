//! The always-on daemon (spec §7). See `docs/architecture/c3-components.md`,
//! section "v2".

pub mod api;
pub mod classify;
pub mod discovery;
pub mod docker;
pub mod embed;
pub mod health;
pub mod log;
pub mod login_env;
pub mod logs;
pub mod metrics;
pub mod process_tree;
pub mod reconcile;
pub mod run;
pub mod snapshot;
pub mod spawn;
pub mod state;
pub mod supervisor;
pub mod tick;
pub mod watch;
