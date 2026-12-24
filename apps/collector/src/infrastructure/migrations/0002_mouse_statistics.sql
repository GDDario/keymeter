ALTER TABLE daily_statistics ADD COLUMN clicks INTEGER NOT NULL DEFAULT 0 CHECK (clicks >= 0);
ALTER TABLE daily_statistics ADD COLUMN scroll_steps INTEGER NOT NULL DEFAULT 0 CHECK (scroll_steps >= 0);
ALTER TABLE daily_statistics ADD COLUMN motion_units INTEGER NOT NULL DEFAULT 0 CHECK (motion_units >= 0);
