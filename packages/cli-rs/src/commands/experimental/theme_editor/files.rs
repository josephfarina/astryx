//! The writes a build makes (`writeWhole`, `track`, `restoreWritten` in
//! `_settings.mjs`/`_palette.mjs`): each recorded in `ctx.run.wrote` with
//! what the file held before, so a failed change puts back exactly that.

use super::context::Ctx;
use super::err::{plain, R};
use std::path::Path;

/// `writeWhole(file, text)` under the record of `ctx.run.wrote`.
pub fn write_whole(ctx: &Ctx, file: &Path, text: &str) -> R<()> {
    {
        let mut run = ctx.run.borrow_mut();
        if let Some(w) = run.wrote.as_mut() {
            if !w.contains_key(file) {
                w.insert(file.to_path_buf(), std::fs::read(file).ok());
            }
        }
    }
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| plain(e.to_string()))?;
    }
    std::fs::write(file, text).map_err(|e| plain(e.to_string()))
}
