ALTER TABLE songs ADD COLUMN lyrics_source TEXT NOT NULL DEFAULT '';
ALTER TABLE songs ADD COLUMN lines_per_slide INTEGER CHECK (lines_per_slide IS NULL OR lines_per_slide BETWEEN 1 AND 20);
