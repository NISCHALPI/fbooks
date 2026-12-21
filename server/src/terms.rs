//! The terms of service and privacy agreement. Everyone agrees before using anything.

/// Raise this whenever `terms.md` changes in meaning: everyone is then asked to agree again.
pub const VERSION: i32 = 1;

pub const TEXT: &str = include_str!("../terms.md");

#[cfg(test)]
mod tests {
    use super::TEXT;

    /// Some agreed answers are only words to the people concerned.
    #[test]
    fn the_terms_say_what_was_promised() {
        for said in [
            "names in it. It is kept after an account is deleted",
            "restoring one can bring deleted accounts and books back",
            "sent to Open Library and Crossref",
            "download your books and delete your account",
            "can only be invited back by the owner",
        ] {
            assert!(TEXT.contains(said), "{said}");
        }
    }
}
