CREATE TABLE card_report_deletions_by_day (
  utc_day INTEGER PRIMARY KEY,
  deleted_count INTEGER NOT NULL,
  highest_deleted_id INTEGER NOT NULL
);

CREATE INDEX card_report_deletions_highest_id
  ON card_report_deletions_by_day (highest_deleted_id);

CREATE TRIGGER card_reports_count_deletion
AFTER DELETE ON card_reports
BEGIN
  INSERT INTO card_report_deletions_by_day (utc_day, deleted_count, highest_deleted_id)
  VALUES (OLD.created_at - OLD.created_at % 86400000, 1, OLD.id)
  ON CONFLICT (utc_day) DO UPDATE SET
    deleted_count = deleted_count + 1,
    highest_deleted_id = max(highest_deleted_id, excluded.highest_deleted_id);
END;
