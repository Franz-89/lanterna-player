//! A translation that caught up with generated text that is not being generated now: it starts again
//! by itself when that entry grows.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Follow {
    /// The file as the player names it.
    pub path: String,
    /// The cache entry of the generated text.
    pub key: String,
    pub target: String,
    /// The run was an automatic one: it goes on only while that is still wanted.
    pub automatic: bool,
}

impl Follow {
    /// A load of the same file keeps what the user asked for by hand; the automatic translation
    /// decides anew.
    pub fn goes_on_with(&self, path: Option<&str>) -> bool {
        !self.automatic && path == Some(self.path.as_str())
    }
}
