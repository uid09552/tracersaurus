-- Trigram indexes for project and service name search (T2.2).
-- Managed Postgres services that allow extensions (RDS, Cloud SQL, Azure) list
-- pg_trgm as a trusted or supported extension; confirm for the target platform.
CREATE EXTENSION IF NOT EXISTS pg_trgm;
