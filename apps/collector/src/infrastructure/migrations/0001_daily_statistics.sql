CREATE TABLE daily_statistics (
    day TEXT PRIMARY KEY NOT NULL,
    keypresses INTEGER NOT NULL CHECK (keypresses >= 0)
) STRICT;
