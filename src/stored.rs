//! A picture where PostgreSQL keeps it.

use std::{convert::Infallible, marker::PhantomData};

use image_metadata_reader::{Metadata, Source};
use pgrx::{
    callconv::{Arg, ArgAbi},
    datum::FromDatum,
    pg_sys,
    pgrx_sql_entity_graph::metadata::{
        ArgumentError, ReturnsError, ReturnsRef, SqlMappingRef, SqlTranslatable, TypeOrigin,
    },
    varlena::varlena_to_byte_slice,
};

/// A `bytea`. PostgreSQL keeps a large one outside its row, in pieces of 2 kB, and only the pieces
/// with notes in them are fetched.
pub struct StoredPicture<'row> {
    value: *mut pg_sys::varlena,
    size: usize,
    row: PhantomData<&'row [u8]>,
}

impl StoredPicture<'_> {
    /// What the picture says about itself, or `None` when the bytes are not a picture.
    pub fn metadata(self) -> Option<Metadata> {
        let Ok(picture) = image_metadata_reader::read(self);
        picture
    }
}

impl Source for StoredPicture<'_> {
    type Error = Infallible;

    fn size(&self) -> u64 {
        self.size as u64
    }

    fn read_exact_at(&mut self, position: u64, buffer: &mut [u8]) -> Result<(), Infallible> {
        // SAFETY: `value` is a varlena for as long as `'row` lasts, and a part of it always comes
        // as a new allocation. Nothing in a varlena is behind the reach of an i32.
        unsafe {
            let part = pg_sys::pg_detoast_datum_slice(self.value, position as i32, buffer.len() as i32);
            buffer.copy_from_slice(varlena_to_byte_slice(part));
            pg_sys::pfree(part.cast());
        }
        Ok(())
    }
}

impl FromDatum for StoredPicture<'_> {
    unsafe fn from_polymorphic_datum(value: pg_sys::Datum, is_null: bool, _type: pg_sys::Oid) -> Option<Self> {
        if is_null {
            return None;
        }
        // SAFETY: the caller vouches for a varlena.
        unsafe {
            let size = pg_sys::toast_raw_datum_size(value) - pg_sys::VARHDRSZ;
            let mut stored = value.cast_mut_ptr();
            // A compressed value can only be unpacked from its start: do that once, not for every part.
            if pg_sys::toast_datum_size(value) < size {
                stored = pg_sys::pg_detoast_datum_packed(stored);
            }
            Some(Self { value: stored, size, row: PhantomData })
        }
    }
}

// SAFETY: the function takes a `bytea`, as said below, and is strict, so the value is not null.
unsafe impl<'row> ArgAbi<'row> for StoredPicture<'row> {
    unsafe fn unbox_arg_unchecked(arg: Arg<'_, 'row>) -> Self {
        unsafe { arg.unbox_arg_using_from_datum() }.expect("a strict function gets no NULL")
    }
}

// SAFETY: a `bytea` is a varlena.
unsafe impl SqlTranslatable for StoredPicture<'_> {
    const TYPE_IDENT: &'static str = "bytea";
    const TYPE_ORIGIN: TypeOrigin = TypeOrigin::External;
    const ARGUMENT_SQL: Result<SqlMappingRef, ArgumentError> = Ok(SqlMappingRef::literal("bytea"));
    const RETURN_SQL: Result<ReturnsRef, ReturnsError> = Ok(ReturnsRef::One(SqlMappingRef::literal("bytea")));
}
