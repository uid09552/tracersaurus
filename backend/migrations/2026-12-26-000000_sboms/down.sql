ALTER TABLE dependencies DROP CONSTRAINT dependencies_sbom_fk;
DROP TABLE sboms;
DROP TABLE sbom_files;
DROP FUNCTION sbom_files_immutable();
