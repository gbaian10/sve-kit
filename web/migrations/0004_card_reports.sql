CREATE TABLE card_reports (
  id INTEGER PRIMARY KEY,
  card_no TEXT,
  printing_int_id INTEGER,
  edition TEXT NOT NULL CHECK (edition IN ('jp', 'en')),
  ui_language TEXT NOT NULL,
  data_version TEXT NOT NULL,
  type TEXT NOT NULL,
  description TEXT NOT NULL,
  contact TEXT,
  source_hash TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'published', 'discarded')),
  issue_number INTEGER UNIQUE,
  processed_at INTEGER,
  publishing INTEGER NOT NULL DEFAULT 0 CHECK (publishing IN (0, 1)),
  CHECK ((card_no IS NULL) <> (printing_int_id IS NULL)),
  CHECK ((status = 'published') = (issue_number IS NOT NULL)),
  CHECK ((status = 'pending') = (processed_at IS NULL)),
  CHECK (publishing = 0 OR status = 'pending')
);

CREATE INDEX card_reports_created ON card_reports (created_at);
CREATE INDEX card_reports_review_queue ON card_reports (status, id DESC);
CREATE INDEX card_reports_contact_expiry ON card_reports (processed_at)
  WHERE contact IS NOT NULL AND processed_at IS NOT NULL;
