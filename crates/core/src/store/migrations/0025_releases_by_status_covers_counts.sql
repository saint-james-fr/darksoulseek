-- The Library counts every release per status, scope and year on each page. With these columns in the index it reads
-- the index alone, already grouped, instead of the whole table. `status` stays first: led by `scope`, the index would
-- tempt SQLite away from the sort indexes whenever a scope is filtered.
DROP INDEX releases_by_status;
CREATE INDEX releases_by_status ON releases (status, scope, year, filed_count);
