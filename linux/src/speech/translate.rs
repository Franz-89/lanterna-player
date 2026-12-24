//! The words of a local translation run.

use std::path::Path;

use lanterna_core::common::messages::Word;
use lanterna_core::speech::catalog::Component;

use crate::i18n;
use lanterna_core::speech::model_policy::Why;

mod texts;

pub(crate) use texts::*;

#[cfg(test)]
mod tests;
