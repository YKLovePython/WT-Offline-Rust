//! Which unavailable patches stop an installation.
//!
//! Any other missing patch only costs the features it lists, and the player may go on without
//! them. A patch tagged with one of these features keeps the copy from running at all, or keeps
//! it apart from the online game: without it the copy would read or write the online game's
//! data, load the anti-cheat, or connect to Gaijin.

use std::collections::BTreeSet;

use wt_exepatch::PatchFailure;

/// The features that make a missing patch blocking.
pub fn essential_features() -> BTreeSet<&'static str> {
    [
        "A-Offline startup",
        "A-Isolation from the official game",
        "A-No Gaijin connections",
    ]
    .into_iter()
    .collect()
}

/// The failures that must stop an installation.
pub fn blocking_failures(failures: &[PatchFailure]) -> Vec<PatchFailure> {
    let essential = essential_features();
    failures
        .iter()
        .filter(|failure| {
            failure
                .features
                .iter()
                .any(|feature| essential.contains(feature.as_str()))
        })
        .cloned()
        .collect()
}
