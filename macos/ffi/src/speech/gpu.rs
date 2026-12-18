//! Is there a graphics processor for the recognition? On the Mac the engines run on Metal, and every
//! Apple Silicon Mac has a GPU that is fast enough for the accurate model (unified memory, no
//! separate card). An Intel Mac has no engine to download, so it answers "none".

use super::logic::Gpu;

/// The GPU class of this Mac, for choosing the model and for offering the local translation.
pub fn detect() -> Gpu {
    if cfg!(target_arch = "aarch64") { Gpu::Discrete } else { Gpu::None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apple_silicon_counts_as_a_full_gpu() {
        assert_eq!(detect() == Gpu::Discrete, cfg!(target_arch = "aarch64"));
    }
}
