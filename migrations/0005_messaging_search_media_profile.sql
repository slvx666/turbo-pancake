-- 2.x phases 2, 4 and 5 (docs/FEATURES_PLAN.md) in one migration, additive only:
-- messaging (reactions, mentions, pins, forwarding, per-member chat settings, delete for
-- me, saved messages), search and media (full-text search, albums, thumbnails, voice
-- messages, link previews) and profile (avatars, statuses, last seen, about, friends).
-- Old clients keep working: every new column has a default and old fields keep their
-- meaning (the first attachment of an album stays in `messages.attachment_id`).

-- ---- Phase 2: messaging ----

-- One row per (message, user, emoji). A change moves the message's change_seq, so it
-- reaches every device through the existing change feed.
CREATE TABLE message_reactions (
    message_id uuid NOT NULL REFERENCES messages (id) ON DELETE CASCADE,
    user_id    uuid NOT NULL REFERENCES users (id),
    emoji      text NOT NULL CHECK (octet_length(emoji) BETWEEN 1 AND 32),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (message_id, user_id, emoji)
);

-- Members named in a message's text (`@username`), found by the server; `mention_all`
-- is `@все` / `@all`. Unread mentions are counted from these against `read_sequence`.
CREATE TABLE message_mentions (
    message_id uuid NOT NULL REFERENCES messages (id) ON DELETE CASCADE,
    user_id    uuid NOT NULL REFERENCES users (id),
    PRIMARY KEY (message_id, user_id)
);
CREATE INDEX message_mentions_by_user ON message_mentions (user_id);
ALTER TABLE messages ADD COLUMN mention_all boolean NOT NULL DEFAULT false;

-- Pinned messages: any member pins; a service line records it.
ALTER TABLE messages
    ADD COLUMN pinned_at timestamptz,
    ADD COLUMN pinned_by uuid REFERENCES users (id),
    ADD COLUMN service_message uuid REFERENCES messages (id);
CREATE INDEX messages_pinned ON messages (conversation_id, pinned_at) WHERE pinned_at IS NOT NULL;
ALTER TABLE messages DROP CONSTRAINT messages_service_code_check;
ALTER TABLE messages ADD CONSTRAINT messages_service_code_check CHECK (service_code IN (
    'group_created', 'member_added', 'member_removed', 'member_left',
    'group_renamed', 'call_ended', 'call_missed', 'call_declined',
    'message_pinned', 'group_avatar'));

-- Forwarded copies name the original author (a snapshot of the name; the source
-- conversation is never revealed).
ALTER TABLE messages
    ADD COLUMN forwarded_from_user uuid REFERENCES users (id),
    ADD COLUMN forwarded_from_name text NOT NULL DEFAULT '';

-- Attachments of a message in order (albums up to 10; a forward links the same files,
-- nothing is uploaded again). `attachments.message_id` stays the message it was sent with.
CREATE TABLE message_attachments (
    message_id    uuid NOT NULL REFERENCES messages (id) ON DELETE CASCADE,
    position      smallint NOT NULL CHECK (position BETWEEN 0 AND 9),
    attachment_id uuid NOT NULL REFERENCES attachments (id) ON DELETE CASCADE,
    PRIMARY KEY (message_id, position),
    UNIQUE (message_id, attachment_id)
);
CREATE INDEX message_attachments_by_attachment ON message_attachments (attachment_id);
-- An album sends several uploads with one message.
DROP INDEX attachments_message_unique;
CREATE INDEX attachments_by_message ON attachments (message_id) WHERE message_id IS NOT NULL;
INSERT INTO message_attachments (message_id, position, attachment_id)
    SELECT id, 0, attachment_id FROM messages WHERE attachment_id IS NOT NULL;

-- "Delete for me": the message is served to this user as a hidden tombstone.
CREATE TABLE message_hidden (
    user_id    uuid NOT NULL REFERENCES users (id),
    message_id uuid NOT NULL REFERENCES messages (id) ON DELETE CASCADE,
    PRIMARY KEY (user_id, message_id)
);

-- Per-member chat settings, synchronised between the member's devices.
-- `muted_until` = 'infinity' mutes for ever.
ALTER TABLE conversation_members
    ADD COLUMN muted_until timestamptz,
    ADD COLUMN pinned_at timestamptz;

-- "Saved messages": a conversation of one member with themselves.
ALTER TABLE conversations DROP CONSTRAINT conversations_kind_check;
ALTER TABLE conversations ADD CONSTRAINT conversations_kind_check
    CHECK (kind IN ('direct', 'group', 'saved'));
CREATE UNIQUE INDEX conversations_saved_owner ON conversations (created_by) WHERE kind = 'saved';

-- ---- Phase 4: search and media ----

-- Full-text search over the members' own text (Russian stemming + exact words).
-- `search_text` is the body in lower case, written by the server (Unicode rules of the
-- server, not of the database: a cluster made with the C locale does not lower-case
-- Cyrillic). Rows from before this migration get the database's `lower()` once.
ALTER TABLE messages ADD COLUMN search_text text;
UPDATE messages SET search_text = lower(body)
 WHERE service_code IS NULL AND sticker = '' AND body IS NOT NULL AND deleted_at IS NULL;
ALTER TABLE messages ADD COLUMN search tsvector GENERATED ALWAYS AS (
    CASE WHEN service_code IS NULL AND sticker = '' AND search_text IS NOT NULL
         THEN to_tsvector('russian', search_text) || to_tsvector('simple', search_text)
         ELSE ''::tsvector END) STORED;
CREATE INDEX messages_search ON messages USING gin (search);
-- Messages with a link (the "Links" tab).
ALTER TABLE messages ADD COLUMN has_link boolean GENERATED ALWAYS AS (
    coalesce(body ~* 'https?://', false)) STORED;
CREATE INDEX messages_links ON messages (conversation_id, server_sequence) WHERE has_link;

-- Picture size and thumbnail (made at upload), voice messages with their waveform.
ALTER TABLE attachments
    ADD COLUMN width       integer NOT NULL DEFAULT 0 CHECK (width >= 0),
    ADD COLUMN height      integer NOT NULL DEFAULT 0 CHECK (height >= 0),
    ADD COLUMN thumbnail   boolean NOT NULL DEFAULT false,
    ADD COLUMN preview     bytea CHECK (octet_length(preview) <= 2048),
    ADD COLUMN voice       boolean NOT NULL DEFAULT false,
    ADD COLUMN duration_ms integer NOT NULL DEFAULT 0 CHECK (duration_ms >= 0),
    ADD COLUMN waveform    bytea CHECK (octet_length(waveform) <= 256);

-- Link previews fetched by the server (cache; `ok = false` remembers a failure).
CREATE TABLE link_previews (
    url         text PRIMARY KEY CHECK (char_length(url) <= 2048),
    fetched_at  timestamptz NOT NULL DEFAULT now(),
    ok          boolean NOT NULL,
    title       text NOT NULL DEFAULT '',
    description text NOT NULL DEFAULT '',
    site_name   text NOT NULL DEFAULT ''
);

-- ---- Phase 5: profile and friends ----

-- Square avatars, 64 and 256 px JPEG, addressed by the SHA-256 of the large one.
CREATE TABLE avatars (
    hash       text PRIMARY KEY CHECK (hash ~ '^[0-9a-f]{64}$'),
    small      bytea NOT NULL,
    large      bytea NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now()
);
ALTER TABLE users
    ADD COLUMN avatar            text REFERENCES avatars (hash),
    ADD COLUMN about             text NOT NULL DEFAULT '' CHECK (char_length(about) <= 190),
    ADD COLUMN presence          text NOT NULL DEFAULT 'online'
        CHECK (presence IN ('online', 'dnd', 'invisible')),
    ADD COLUMN status_text       text NOT NULL DEFAULT '' CHECK (char_length(status_text) <= 128),
    ADD COLUMN status_expires_at timestamptz,
    ADD COLUMN last_seen_at      timestamptz,
    ADD COLUMN last_seen_hidden  boolean NOT NULL DEFAULT false;
ALTER TABLE conversations ADD COLUMN avatar text REFERENCES avatars (hash);

-- Friends = direct-chat partners plus people added by username. `friend = false` hides a
-- direct-chat partner from the list.
CREATE TABLE friends (
    user_id    uuid NOT NULL REFERENCES users (id),
    friend_id  uuid NOT NULL REFERENCES users (id),
    friend     boolean NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, friend_id),
    CHECK (user_id <> friend_id)
);
CREATE INDEX friends_by_friend ON friends (friend_id) WHERE friend;
