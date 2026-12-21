DO $$
BEGIN
  IF EXISTS (SELECT 1 FROM tenants WHERE name COLLATE "C" !~ '^[a-z][a-z0-9-]{1,61}[a-z0-9]$') THEN
    RAISE EXCEPTION 'cannot revert tenant names while names outside the old rule exist';
  END IF;
END
$$;

ALTER TABLE tenants DROP CONSTRAINT tenants_name_shape;
ALTER TABLE tenants ALTER COLUMN name TYPE text COLLATE "default";
ALTER TABLE tenants ADD CONSTRAINT tenants_name_shape
  CHECK (name ~ '^[a-z][a-z0-9-]{1,61}[a-z0-9]$');
