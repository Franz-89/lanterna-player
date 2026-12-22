//! The words of a local translation run.

use std::path::Path;

use lanterna_core::speech::catalog::{self, Component};

use super::logic;
use super::models::{self, Why};
use crate::i18n;
use crate::i18n::Key;

mod texts;

pub(crate) use texts::*;

#[cfg(test)]
mod tests;
