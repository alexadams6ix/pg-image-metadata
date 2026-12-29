# image_metadata for PostgreSQL

A [PostgreSQL](https://www.postgresql.org) extension that reads what the pictures in your tables say about themselves:
size, camera, lens, date, place, title, keywords, and whether a picture is marked as made or edited with AI.

```sql
CREATE EXTENSION image_metadata;

SELECT p.id, m.width, m.height, m.camera_model, m.taken_at
FROM photos p, image_metadata(p.content) m;
```

It reads JPEG, PNG, WebP, HEIC, AVIF and TIFF, and the size of GIF, from `bytea`. It never decodes pixels, and of a large
picture it fetches only the parts that hold the notes. In a table with 200 pictures of 5 MB each, finding the ones that
are marked as AI took 11 ms, then 3 ms, and touched 1,362 of the 125,342 pages. A checksum over the same pictures, which
has to read them whole, took 730 ms (PostgreSQL 18 on an M-series MacBook, files in the disk cache).

## Functions

| Function | Returns |
|---|---|
| `image_metadata(content bytea)` | One record of the type `image_metadata`, with the columns below. `NULL` when the bytes are not a picture in one of these formats. |
| `image_ai_origin(content bytea)` | Only the AI mark, as `text`: `'generated'`, `'edited'` or `NULL`. |

Both are immutable and parallel safe, so they work in generated columns, indexes and constraints.

## What you can do with it

Keep the AI mark of every upload in a column that fills itself:

```sql
ALTER TABLE uploads
    ADD COLUMN ai_origin text GENERATED ALWAYS AS (image_ai_origin(content)) STORED;

SELECT ai_origin, count(*) FROM uploads GROUP BY ai_origin;
```

Refuse pictures that still tell the world where they were taken:

```sql
ALTER TABLE uploads
    ADD CONSTRAINT no_place CHECK ((image_metadata(content)).latitude IS NULL);
```

Find the focal lengths you really use:

```sql
SELECT round(m.focal_length) AS mm, count(*) AS photos
FROM photos p, image_metadata(p.content) m
WHERE m.focal_length IS NOT NULL
GROUP BY mm ORDER BY photos DESC;
```

Pictures outside a table work too, but they are loaded whole first:

```sql
SELECT * FROM image_metadata(pg_read_binary_file('/srv/photos/tower.jpg'));
SELECT * FROM image_metadata(lo_get(16409));
```

Put the function into `FROM`, as above. `SELECT (image_metadata(content)).*` looks shorter, but PostgreSQL then calls the
function once for every column.

## Install

It runs on PostgreSQL 15 to 19.

On Debian and Ubuntu, take the package for your version from the
[releases](https://github.com/alexadams6ix/pg-image-metadata/releases). They are built on Ubuntu 22.04, for Intel/AMD and
ARM, and also fit Debian 12 and everything newer:

```shell
sudo apt install ./postgresql-18-image-metadata_0.1.1_amd64.deb
```

From source you need Rust and the headers of your PostgreSQL:

```shell
cargo install --locked cargo-pgrx --version 0.19.5
git clone https://github.com/alexadams6ix/pg-image-metadata
cd pg-image-metadata
cargo pgrx init --pg18 "$(which pg_config)"
cargo pgrx install --release --pg-config "$(which pg_config)"
```

Then `CREATE EXTENSION image_metadata;` in your database, or `ALTER EXTENSION image_metadata UPDATE;` where an older
version was there before. The extension is trusted, so whoever may create objects in a
database can add it there without being a superuser. Hosted databases such as Amazon RDS only allow the extensions on
their own list, and this one is not on it.

## Columns

| Column | Type | From |
|---|---|---|
| `format` | `text` | the file itself: `jpeg`, `png`, `webp`, `heic`, `avif`, `tiff` or `gif` |
| `width`, `height` | `integer` | the file itself, before the picture is turned |
| `orientation` | `integer` | EXIF, then XMP, 1 to 8: how to turn the picture before showing it |
| `taken_at` | `timestamp` | EXIF, then XMP. The time on the clock of the camera, without a time zone. A date alone becomes midnight |
| `camera_make`, `camera_model`, `lens_model` | `text` | EXIF, then XMP |
| `focal_length` | `double precision` | EXIF, in millimetres |
| `f_number` | `double precision` | EXIF |
| `exposure_time` | `double precision` | EXIF, in seconds |
| `iso` | `integer` | EXIF |
| `latitude`, `longitude` | `double precision` | EXIF, in degrees. South and west are negative |
| `altitude` | `double precision` | EXIF, in metres |
| `software` | `text` | EXIF, then XMP, then PNG text |
| `title` | `text` | XMP, then PNG text |
| `description`, `creator`, `copyright` | `text` | XMP, then EXIF, then PNG text |
| `keywords` | `text[]` | XMP |
| `ai_origin` | `text` | see below |
| `ai_evidence` | `text` | see below |
| `ai_system` | `text` | the AI model or program, where the file names one |
| `has_c2pa` | `boolean` | whether the file carries Content Credentials |

In a database that is not UTF-8, letters it cannot store become question marks.

## The AI columns

`ai_origin` is `'generated'` when the file says that AI made the whole picture, and `'edited'` when it says that AI made
parts of it. `ai_evidence` tells you where that is written. When there are several marks, the first in this list counts.

| `ai_evidence` | What was found |
|---|---|
| `c2pa` | A digital source type inside [Content Credentials](https://c2pa.org) |
| `iptc` | The [digital source type](https://cv.iptc.org/newscodes/digitalsourcetype/) of the IPTC standard, in XMP |
| `parameters` | The settings that Stable Diffusion programs and ComfyUI write into their pictures |
| `aigc` | The label of the Chinese standard GB 45438-2025, when it says "1" (certain) |

Two things to know before you build on it:

- A mark is what the writer of the file claims. This extension does not check the signature of Content Credentials.
- `NULL` does not mean that a person made the picture. Many programs write no mark, and most websites remove marks when
  a picture is uploaded.

## Not read

IPTC-IIM records, maker notes, XMP in GIF files, compressed C2PA manifests, and videos.

## Test

```shell
cargo pgrx test pg18
```

The files are read by `image_metadata_reader`, a crate without unsafe code that also has its own tests with damaged
files. It lives with the same extension [for DuckDB](https://github.com/alexadams6ix/duckdb-image-metadata), where the
test pictures come from too.

## Who makes this

[Imagera](https://imagera.ai), an AI image and video studio. Pictures generated there are marked as AI in the file, and
we wanted to find such marks with a query. The extension needs no account and sends nothing anywhere. MIT license.
