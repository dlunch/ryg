use zerocopy::{FromBytes, Immutable, KnownLayout, Unaligned};

use crate::Error;

/// The part of a file that is not read yet.
#[derive(Clone, Copy)]
pub struct Reader<'a>(pub &'a [u8]);

impl<'a> Reader<'a> {
    pub fn read<T: FromBytes + KnownLayout + Immutable + Unaligned>(&mut self) -> Result<&'a T, Error> {
        let (value, rest) = T::ref_from_prefix(self.0).map_err(|_| Error::Truncated)?;
        self.0 = rest;

        Ok(value)
    }

    pub fn read_slice<T: FromBytes + Immutable + Unaligned>(&mut self, count: u32) -> Result<&'a [T], Error> {
        let (values, rest) = <[T]>::ref_from_prefix_with_elems(self.0, count as usize).map_err(|_| Error::Truncated)?;
        self.0 = rest;

        Ok(values)
    }
}
