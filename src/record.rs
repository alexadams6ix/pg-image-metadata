//! The notes of a picture as the type `image_metadata` of `sql/type.sql`.

use std::ptr;

use image_metadata_reader::{FIELDS, Field, Metadata, Value};
use pgrx::{
    PgTupleDesc,
    callconv::{BoxRet, FcInfo},
    datum::{Datum, IntoDatum},
    heap_tuple::PgHeapTuple,
    pg_sys,
    pgrx_sql_entity_graph::metadata::{
        ArgumentError, ReturnsError, ReturnsRef, SqlMappingRef, SqlTranslatable, TypeOrigin,
    },
};

/// NULL when there was no picture.
pub struct Record(pub Option<Metadata>);

// SAFETY: the values are written for the columns that PostgreSQL itself names for this call, each
// only where name and type agree.
unsafe impl BoxRet for Record {
    unsafe fn box_into<'fcx>(self, call: &mut FcInfo<'fcx>) -> Datum<'fcx> {
        let Some(picture) = self.0 else {
            return call.return_null();
        };
        unsafe {
            let mut columns = ptr::null_mut();
            pg_sys::get_call_result_type(call.as_mut_ptr(), ptr::null_mut(), &mut columns);
            let columns = PgTupleDesc::from_pg_is_copy(columns);
            let values: Vec<_> = columns
                .iter()
                .map(|column| {
                    let is_column = |field: &&Field| field.name == column.name() && type_of(field) == column.atttypid;
                    write(FIELDS.iter().find(is_column)?, &picture)
                })
                .collect();
            let row = PgHeapTuple::from_datums(columns, values).expect("one value for every column");
            call.return_optional_datum(row.into_composite_datum())
        }
    }
}

// SAFETY: see above; the type is made by `sql/type.sql`.
unsafe impl SqlTranslatable for Record {
    const TYPE_IDENT: &'static str = pgrx::pgrx_resolved_type!(Record);
    const TYPE_ORIGIN: TypeOrigin = TypeOrigin::ThisExtension;
    const ARGUMENT_SQL: Result<SqlMappingRef, ArgumentError> = Ok(SqlMappingRef::literal("image_metadata"));
    const RETURN_SQL: Result<ReturnsRef, ReturnsError> = Ok(ReturnsRef::One(SqlMappingRef::literal("image_metadata")));
}

pub fn type_of(field: &Field) -> pg_sys::Oid {
    match field.value {
        Value::Flag(_) => pg_sys::BOOLOID,
        Value::Number(_) => pg_sys::INT4OID,
        Value::Fraction(_) => pg_sys::FLOAT8OID,
        Value::Time(_) => pg_sys::TIMESTAMPOID,
        Value::Text(_) => pg_sys::TEXTOID,
        Value::Words(_) => pg_sys::TEXTARRAYOID,
    }
}

fn write(field: &Field, picture: &Metadata) -> Option<pg_sys::Datum> {
    match field.value {
        Value::Flag(value) => value(picture).into_datum(),
        Value::Number(value) => i32::try_from(value(picture)?).ok().into_datum(),
        Value::Fraction(value) => value(picture).into_datum(),
        // PostgreSQL counts its microseconds from the year 2000.
        Value::Time(value) => (value(picture)? - EPOCH).into_datum(),
        Value::Text(value) => value(picture).map(Text).into_datum(),
        Value::Words(value) => value(picture).iter().map(|word| Text(word)).collect::<Vec<_>>().into_datum(),
    }
}

const EPOCH: i64 = (pg_sys::POSTGRES_EPOCH_JDATE - pg_sys::UNIX_EPOCH_JDATE) as i64 * 86_400_000_000;

/// Text in the encoding of the database. A letter that an old encoding does not have becomes a
/// question mark: one name in one picture must not stop a query over all of them.
struct Text<'a>(&'a str);

impl IntoDatum for Text<'_> {
    fn into_datum(self) -> Option<pg_sys::Datum> {
        // SAFETY: the converter gets one letter and room for more than it can become.
        unsafe {
            let encoding = pg_sys::GetDatabaseEncoding();
            if encoding == UTF8 || encoding == SQL_ASCII {
                return self.0.into_datum();
            }
            let converter = pg_sys::FindDefaultConversionProc(UTF8, encoding);
            let convert = |letter: &mut str, room: &mut [u8]| {
                let (from, from_size) = (letter.as_mut_ptr(), letter.len() as i32);
                let (to, to_size) = (room.as_mut_ptr(), room.len() as i32);
                converter != pg_sys::InvalidOid
                    && pg_sys::pg_do_encoding_conversion_buf(
                        converter, UTF8, encoding, from, from_size, to, to_size, true,
                    ) == from_size
            };
            let mut text = Vec::with_capacity(self.0.len());
            for letter in self.0.chars() {
                let mut room = [0; 32];
                if letter.is_ascii() {
                    text.push(letter as u8);
                } else if convert(letter.encode_utf8(&mut [0; 4]), &mut room) {
                    text.extend(room.iter().take_while(|byte| **byte != 0));
                } else {
                    text.push(b'?');
                }
            }
            text.as_slice().into_datum()
        }
    }

    fn type_oid() -> pg_sys::Oid {
        pg_sys::TEXTOID
    }
}

const UTF8: i32 = pg_sys::pg_enc::PG_UTF8 as i32;
const SQL_ASCII: i32 = pg_sys::pg_enc::PG_SQL_ASCII as i32;
