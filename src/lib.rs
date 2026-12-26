//! What the pictures in a database say about themselves: `image_metadata(bytea)` gives all of it
//! as one record, `image_ai_origin(bytea)` only whether a picture is marked as AI.

mod record;
mod stored;

use pgrx::prelude::*;

use crate::{record::Record, stored::StoredPicture};

pgrx::pg_module_magic!(name, version);

extension_sql_file!("../sql/type.sql", name = "type", creates = [Type(Record)]);
extension_sql_file!("../sql/comments.sql", name = "comments", finalize);

/// Everything the picture says about itself; NULL when the bytes are not a picture.
#[pg_extern(immutable, strict, parallel_safe, cost = 100)]
fn image_metadata(content: StoredPicture) -> Record {
    Record(content.metadata())
}

/// `generated` or `edited`; NULL for a picture without a mark, which can still be made with AI.
#[pg_extern(immutable, strict, parallel_safe, cost = 100)]
fn image_ai_origin(content: StoredPicture) -> Option<&'static str> {
    content.metadata()?.ai_origin()
}

#[cfg(any(test, feature = "pg_test"))]
#[pg_schema]
mod tests {
    use image_metadata_reader::FIELDS;
    use pgrx::prelude::*;

    use crate::record::type_of;

    const PHOTO: &[u8] = include_bytes!("../test/images/photo.jpg");
    const GENERATED: &[u8] = include_bytes!("../test/images/generated.png");
    const EDITED: &[u8] = include_bytes!("../test/images/edited.jpg");

    /// The answer to a query about one picture, as text.
    fn ask(query: &str, picture: &[u8]) -> Option<String> {
        Spi::get_one_with_args(query, &[picture.into()]).expect(query)
    }

    #[pg_test]
    fn every_field_has_its_column() {
        let columns = "SELECT attname::text, atttypid FROM pg_attribute
            WHERE attrelid = 'image_metadata'::regclass AND attnum > 0 ORDER BY attnum";
        let columns: Vec<(String, pg_sys::Oid)> = Spi::connect(|client| {
            let rows = client.select(columns, None, &[]).unwrap();
            rows.map(|row| (row.get(1).unwrap().unwrap(), row.get(2).unwrap().unwrap())).collect()
        });
        let fields: Vec<_> = FIELDS.iter().map(|field| (field.name.to_owned(), type_of(field))).collect();
        assert_eq!(columns, fields);
    }

    #[pg_test]
    fn reads_every_column_of_a_photo() {
        let record = concat!(
            r#"(jpeg,4032,3024,6,"2026-12-25 18:50:25",Example,"Camera One","35mm F2.8",35,2.8,0.004,200,"#,
            r#"43.6426,-79.3871,76.5,"Firmware 1.2","Tower at night","The tower & the lake","Ada, Grace","#,
            r#""(c) Ada and Grace","{toronto,tower,night}",,,,f)"#
        );
        assert_eq!(ask("SELECT image_metadata($1)::text", PHOTO).as_deref(), Some(record));
    }

    #[pg_test]
    fn finds_marks_of_ai() {
        let origin = "SELECT image_ai_origin($1)";
        assert_eq!(ask(origin, GENERATED).as_deref(), Some("generated"));
        assert_eq!(ask(origin, EDITED).as_deref(), Some("edited"));
        assert_eq!(ask(origin, PHOTO), None);
    }

    #[pg_test]
    fn gives_null_for_anything_else() {
        for bytes in [&b""[..], b"\xFF\xD8", include_bytes!("../test/images/not-a-picture.txt")] {
            assert_eq!(ask("SELECT image_metadata($1)::text", bytes), None);
        }
        assert_eq!(Spi::get_one::<bool>("SELECT image_metadata(NULL) IS NULL"), Ok(Some(true)));
    }

    #[pg_test]
    fn reads_large_pictures_in_parts() {
        Spi::run(
            "CREATE TABLE pictures (apart bytea, packed bytea);
             ALTER TABLE pictures ALTER apart SET STORAGE EXTERNAL, ALTER packed SET STORAGE EXTENDED",
        )
        .unwrap();
        let large = [PHOTO, &vec![0; 5_000_000]].concat();
        Spi::run_with_args("INSERT INTO pictures VALUES ($1, $1)", &[large.as_slice().into()]).unwrap();
        let sizes = "SELECT pg_column_size(apart) > 5000000 AND pg_column_size(packed) < 100000 FROM pictures";
        assert_eq!(Spi::get_one::<bool>(sizes), Ok(Some(true)));

        let same = "SELECT image_metadata(packed) = image_metadata($1) FROM pictures";
        assert_eq!(Spi::get_one_with_args::<bool>(same, &[PHOTO.into()]), Ok(Some(true)));

        let read = "SELECT pg_stat_get_xact_blocks_fetched(reltoastrelid) FROM pg_class WHERE relname = 'pictures'";
        let before = Spi::get_one::<i64>(read).unwrap().unwrap();
        let same = "SELECT image_metadata(apart) = image_metadata($1) FROM pictures";
        assert_eq!(Spi::get_one_with_args::<bool>(same, &[PHOTO.into()]), Ok(Some(true)));
        let blocks = Spi::get_one::<i64>(read).unwrap().unwrap() - before;
        assert!((1..100).contains(&blocks), "{blocks} blocks read for a picture of more than 600");
    }

    #[pg_test]
    fn fills_a_generated_column() {
        Spi::run(
            "CREATE TABLE uploads (
                content bytea,
                ai_origin text GENERATED ALWAYS AS (image_ai_origin(content)) STORED,
                metadata image_metadata GENERATED ALWAYS AS (image_metadata(content)) STORED
            );
            CREATE INDEX ON uploads (((metadata).taken_at))",
        )
        .unwrap();
        Spi::run_with_args("INSERT INTO uploads VALUES ($1), ($2)", &[PHOTO.into(), GENERATED.into()]).unwrap();
        let marked = "SELECT string_agg((metadata).format, ',') FROM uploads WHERE ai_origin = 'generated'";
        assert_eq!(Spi::get_one::<&str>(marked), Ok(Some("png")));
    }
}

/// Looked for by `cargo pgrx test`.
#[cfg(test)]
pub mod pg_test {
    pub fn setup(_options: Vec<&str>) {}

    #[must_use]
    pub fn postgresql_conf_options() -> Vec<&'static str> {
        Vec::new()
    }
}
