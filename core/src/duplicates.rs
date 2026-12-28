//! Group membership and eligibility, independent of how files are indexed.
use std::ops::{BitAnd, BitOr, Not};

pub const SAMPLE_SECONDS: u32 = 30;
pub const PAGE_SIZE: u32 = 30;
pub enum Field {
    Digest,
    Series,
    Year,
    Season,
    Episode,
    Cut,
}
pub const EXACT: &[Field] = &[Field::Digest];
pub const RELATED: &[Field] = &[
    Field::Series,
    Field::Year,
    Field::Season,
    Field::Episode,
    Field::Cut,
];
pub const LABEL: &[Field] = &[Field::Series, Field::Year, Field::Season, Field::Episode];
pub fn exact<T: BitAnd<Output = T> + Not<Output = T>>(known: T, ignored: T) -> T {
    known & !ignored
}
pub fn related<T: BitAnd<Output = T> + Not<Output = T>>(named: T, ignored: T) -> T {
    named & !ignored
}
pub fn versions<T: BitAnd<Output = T> + BitOr<Output = T>>(
    multiple: T,
    distinct: T,
    unknown: T,
) -> T {
    multiple & (distinct | unknown)
}
pub fn sample<T: BitAnd<Output = T> + BitOr<Output = T> + Not<Output = T>>(
    ignored: T,
    peer_ignored: T,
    same_cut: T,
    unknown: T,
    different: T,
) -> T {
    !ignored & !peer_ignored & same_cut & (unknown | different)
}
