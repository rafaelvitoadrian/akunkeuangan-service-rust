-- Retain financial history. Existing rows remain visible.
ALTER TABLE category ADD COLUMN archived_at timestamptz;
ALTER TABLE transaksikeuangan ADD COLUMN archived_at timestamptz;
CREATE INDEX tk_active_category ON transaksikeuangan(category_id) WHERE archived_at IS NULL;
