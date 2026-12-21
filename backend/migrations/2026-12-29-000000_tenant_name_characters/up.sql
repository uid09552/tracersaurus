ALTER TABLE tenants DROP CONSTRAINT tenants_name_shape;
ALTER TABLE tenants ALTER COLUMN name TYPE text COLLATE "C";
ALTER TABLE tenants ADD CONSTRAINT tenants_name_shape
  CHECK (name COLLATE "C" ~ '^[A-Za-z][A-Za-z0-9_-]{1,61}[A-Za-z0-9]$');
