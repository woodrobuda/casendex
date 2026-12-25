// Copyright 2026 Roy Woods
// Research and non-clinical use only. Synthetic data only.
#![forbid(unsafe_code)]

pub mod ai;
pub mod error;
pub mod html;
pub mod httpapi;
pub mod money;
pub mod pages;
pub mod store;
pub mod util;
pub mod webui;

pub use error::AppError;
pub use store::{Principal, Rcm, CASE_STATUSES, ROLES, VARIANCE_METRICS};
pub use util::Clock;
