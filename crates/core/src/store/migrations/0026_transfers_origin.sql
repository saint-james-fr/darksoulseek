-- Who asked for the download. A failover happens hours later, in the background; the request it queues is still the
-- user's when the download was, and user work does not wait for the automation window.
ALTER TABLE transfers ADD COLUMN origin TEXT NOT NULL DEFAULT 'background'
    CHECK (origin IN ('user', 'auto', 'background'));
