CREATE TABLE attachments (
    id              uuid PRIMARY KEY,
    conversation_id uuid NOT NULL REFERENCES conversations (id) ON DELETE CASCADE,
    uploader_id     uuid NOT NULL REFERENCES users (id),
    file_name       text NOT NULL,
    content_type    text NOT NULL,
    size_bytes      bigint NOT NULL CHECK (size_bytes >= 0),
    sha256          text NOT NULL CHECK (sha256 ~ '^[0-9a-f]{64}$'),
    image           boolean NOT NULL DEFAULT false,
    message_id      uuid,
    created_at      timestamptz NOT NULL DEFAULT now(),
    expires_at      timestamptz NOT NULL DEFAULT now() + interval '24 hours'
);
ALTER TABLE messages ADD COLUMN attachment_id uuid REFERENCES attachments (id) ON DELETE SET NULL;
ALTER TABLE attachments ADD CONSTRAINT attachments_message
    FOREIGN KEY (message_id) REFERENCES messages (id) ON DELETE SET NULL;
ALTER TABLE attachments ALTER COLUMN expires_at DROP NOT NULL;
CREATE UNIQUE INDEX attachments_message_unique ON attachments (message_id)
    WHERE message_id IS NOT NULL;
CREATE INDEX attachments_expiry ON attachments (expires_at)
    WHERE message_id IS NULL;
