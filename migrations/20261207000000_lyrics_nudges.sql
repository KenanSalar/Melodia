-- How far a listener moved a track's timed lyrics against the song, apart from the tracks table so
-- a rename or a move keeps it with the row. sheet is a print of the sheet it was set on, and a row
-- applies only while the track's sheet still prints the same (library::lyrics::nudge).
CREATE TABLE IF NOT EXISTS lyrics_nudges (
    track_id INTEGER PRIMARY KEY REFERENCES tracks (id) ON DELETE CASCADE,
    sheet BLOB NOT NULL,
    nudge_ms INTEGER NOT NULL
);
