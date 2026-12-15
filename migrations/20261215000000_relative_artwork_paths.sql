-- Every artwork column names its file relative to the data root, as config::stored_artwork_path
-- writes it: the store's folder and the file's name, so a renamed or copied root keeps its covers
-- and logos. A value is rewritten only where its file sits directly in a store, whichever
-- separator it was written with; anything else stays absolute, which Paths::artwork_file reads as
-- it is.
CREATE TEMP TABLE relative_artwork (stored TEXT PRIMARY KEY, relative TEXT NOT NULL);

-- rtrim against the value stripped of every '/' drops the characters after its last '/', which
-- SQLite has no reverse search for. Applied twice, it cuts off the file and then its folder.
INSERT INTO
    relative_artwork (stored, relative)
WITH
    stored (path) AS (
        SELECT DISTINCT
            path
        FROM
            (
                SELECT artwork_path AS path FROM tracks
                UNION ALL
                SELECT artwork_path FROM albums
                UNION ALL
                SELECT image_path FROM artists
                UNION ALL
                SELECT thumbnail_path FROM playlists
                UNION ALL
                SELECT artwork_path FROM radio_stations
                UNION ALL
                SELECT artwork_path FROM radio_logo_answers
            )
        WHERE
            path IS NOT NULL
            AND path <> ''
    ),
    slashed (path, slashed) AS (
        SELECT path, replace(path, '\', '/') FROM stored
    ),
    folder (path, slashed, folder) AS (
        SELECT path, slashed, rtrim(slashed, replace(slashed, '/', '')) FROM slashed
    ),
    parent (path, slashed, parent) AS (
        SELECT path, slashed, substr(folder, 1, length(folder) - 1) FROM folder
    ),
    cut (path, slashed, parent, at) AS (
        SELECT path, slashed, parent, length(rtrim(parent, replace(parent, '/', ''))) FROM parent
    )
SELECT
    path,
    substr(slashed, at + 1)
FROM
    cut
WHERE
    substr(parent, at + 1) IN ('artwork', 'artists', 'radio-logos');

UPDATE tracks
SET
    artwork_path = (
        SELECT relative FROM relative_artwork WHERE stored = tracks.artwork_path
    )
WHERE
    artwork_path IN (SELECT stored FROM relative_artwork);

UPDATE albums
SET
    artwork_path = (
        SELECT relative FROM relative_artwork WHERE stored = albums.artwork_path
    )
WHERE
    artwork_path IN (SELECT stored FROM relative_artwork);

UPDATE artists
SET
    image_path = (
        SELECT relative FROM relative_artwork WHERE stored = artists.image_path
    )
WHERE
    image_path IN (SELECT stored FROM relative_artwork);

UPDATE playlists
SET
    thumbnail_path = (
        SELECT relative FROM relative_artwork WHERE stored = playlists.thumbnail_path
    )
WHERE
    thumbnail_path IN (SELECT stored FROM relative_artwork);

UPDATE radio_stations
SET
    artwork_path = (
        SELECT relative FROM relative_artwork WHERE stored = radio_stations.artwork_path
    )
WHERE
    artwork_path IN (SELECT stored FROM relative_artwork);

UPDATE radio_logo_answers
SET
    artwork_path = (
        SELECT relative FROM relative_artwork WHERE stored = radio_logo_answers.artwork_path
    )
WHERE
    artwork_path IN (SELECT stored FROM relative_artwork);

DROP TABLE relative_artwork;
