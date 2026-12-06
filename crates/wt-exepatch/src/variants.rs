//! Choosing the variant of a patch that fits the game files at hand. Every variant is tried;
//! the patch applies only when exactly one of them does. None applying means the build differs
//! from every build a variant was written for; two applying means the variants do not tell
//! builds apart, which is a definition bug, so the patch is refused rather than guessed.

use crate::error::{Error, ErrorKind, Result};

pub trait Variant {
    /// The game version this variant was written against; names the variant.
    fn written_for(&self) -> &str;
}

pub struct Chosen<'a, V, T> {
    pub variant: &'a V,
    pub value: T,
}

/// Run `attempt` on every variant and keep the one that applies.
///
/// `attempt` returns the variant's result, or an error saying why it does not apply. Only
/// definition, locate and verify errors are treated as "does not apply"; a format error means
/// the executable itself could not be read and stops the whole plan.
pub fn choose_variant<'a, V: Variant, T>(
    variants: &'a [V],
    mut attempt: impl FnMut(&V) -> Result<T>,
) -> Result<Chosen<'a, V, T>> {
    let mut applied: Vec<Chosen<'a, V, T>> = Vec::new();
    let mut reasons: Vec<String> = Vec::new();
    for variant in variants {
        match attempt(variant) {
            Ok(value) => applied.push(Chosen { variant, value }),
            Err(error) if error.kind() == ErrorKind::Format => return Err(error),
            Err(error) => {
                let message = error.to_string();
                reasons.push(if variants.len() == 1 {
                    message
                } else {
                    format!("variant {}: {message}", variant.written_for())
                });
            }
        }
    }
    if applied.len() > 1 {
        let names = applied
            .iter()
            .map(|chosen| chosen.variant.written_for())
            .collect::<Vec<_>>()
            .join(" and ");
        return Err(Error::locate(format!(
            "variants {names} all apply, so the choice is ambiguous"
        )));
    }
    match applied.into_iter().next() {
        Some(chosen) => Ok(chosen),
        None => Err(Error::locate(reasons.join("; "))),
    }
}
