//! `pdf.rs` for systems without a PDF writer yet (picked in `print/mod.rs`); `platform::PRINT`
//! is false there, so the Print dialog never opens and this is never reached.
use super::layout::{Para, Setup};
use anyhow::{Result, bail};
use std::path::Path;

pub(crate) fn write(_path: &Path, _paras: &[Para], _setup: &Setup, _columns: usize, _printed: &str) -> Result<usize> {
    bail!("printing isn't available on this system yet")
}
