-- 2.x phase 1 (docs/FEATURES_PLAN.md): service messages (group events, call history) and a
-- per-member history boundary ("clear history" / "delete chat" only for oneself).

-- A service message is written by the server about an event; `body` keeps a readable
-- fallback for older clients, the code and its parameters drive the new ones.
ALTER TABLE messages
    ADD COLUMN service_code text CHECK (service_code IN (
        'group_created', 'member_added', 'member_removed', 'member_left',
        'group_renamed', 'call_ended', 'call_missed', 'call_declined')),
    ADD COLUMN service_user uuid REFERENCES users (id),
    ADD COLUMN service_text text NOT NULL DEFAULT '',
    ADD COLUMN service_value bigint NOT NULL DEFAULT 0;

-- A sticker from the clients' embedded pack, by id (the picture never leaves the app).
ALTER TABLE messages
    ADD COLUMN sticker text NOT NULL DEFAULT '' CHECK (sticker ~ '^[a-z0-9_]{0,32}$');

-- Messages up to `cleared_sequence` are no longer served to this member. `hidden` leaves
-- the conversation out of the member's list while it has nothing newer.
ALTER TABLE conversation_members
    ADD COLUMN cleared_sequence bigint NOT NULL DEFAULT 0 CHECK (cleared_sequence >= 0),
    ADD COLUMN hidden boolean NOT NULL DEFAULT false;
