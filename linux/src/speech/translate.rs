//! The words of a local translation run.

use std::path::Path;

use lanterna_core::speech::catalog::Component;

use super::models::Why;
use crate::i18n;

mod texts;

pub(crate) use texts::*;

#[cfg(test)]
mod tests;
