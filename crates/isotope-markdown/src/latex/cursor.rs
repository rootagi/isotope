//! Byte cursor over TeX source.

/// Byte cursor over the TeX source.
pub(super) struct Cursor<'a> {
    pub(super) src: &'a str,
    pub(super) pos: usize,
}

