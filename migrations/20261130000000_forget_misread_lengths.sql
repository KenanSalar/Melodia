-- Lengths past the most milliseconds a track displays, which only a misread header or sheet claims
-- and the ingest refuses (media::ingest::metadata's MAX_DURATION_MS). One saturated to the i64
-- limit overflows a sum: SUM fails and a stats trigger's total turns REAL. Each is forgotten, every
-- row of its file unstamped so the next scan reads the file again, and the totals summed afresh.
UPDATE tracks
SET
    date_modified = NULL
WHERE
    file_path IN (
        SELECT
            file_path
        FROM
            tracks
        WHERE
            duration_ms > 2147483647
    );

UPDATE tracks
SET
    duration_ms = 0
WHERE
    duration_ms > 2147483647;

UPDATE albums
SET
    total_duration_ms = COALESCE(
        (
            SELECT
                SUM(duration_ms)
            FROM
                tracks
            WHERE
                album_id = albums.id
        ),
        0
    );

UPDATE artists
SET
    total_duration_ms = COALESCE(
        (
            SELECT
                SUM(t.duration_ms)
            FROM
                track_artists ta
                JOIN tracks t ON t.id = ta.track_id
            WHERE
                ta.artist_id = artists.id
        ),
        0
    );

UPDATE genres
SET
    total_duration_ms = COALESCE(
        (
            SELECT
                SUM(t.duration_ms)
            FROM
                track_genres tg
                JOIN tracks t ON t.id = tg.track_id
            WHERE
                tg.genre_id = genres.id
        ),
        0
    );

UPDATE playlists
SET
    total_duration_ms = COALESCE(
        (
            SELECT
                SUM(t.duration_ms)
            FROM
                playlist_items pi
                JOIN tracks t ON t.id = pi.track_id
            WHERE
                pi.playlist_id = playlists.id
        ),
        0
    );
