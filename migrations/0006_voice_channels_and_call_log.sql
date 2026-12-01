-- 2.x phase 3 (docs/FEATURES_PLAN.md): group voice chats and a durable call log.
--
-- Calls themselves stay in the server's memory (who is connected right now). This log
-- keeps what must survive a restart: which calls were open, when they started and who
-- was in them, so a call cut by a crash or an update still gets its history line
-- (`end_reason = 'restart'`) instead of disappearing without a trace.

CREATE TABLE calls (
    id uuid PRIMARY KEY,
    conversation_id uuid NOT NULL REFERENCES conversations (id) ON DELETE CASCADE,
    started_by uuid NOT NULL REFERENCES users (id),
    -- A group's voice chat: joined silently, nobody is rung.
    voice_channel boolean NOT NULL DEFAULT false,
    started_at timestamptz NOT NULL DEFAULT now(),
    -- A second member joined (direct: the call was answered).
    answered_at timestamptz,
    -- Refreshed about once a minute while the call is open: after a crash it says until
    -- when the call was known to be alive.
    alive_at timestamptz,
    ended_at timestamptz,
    end_reason text CHECK (end_reason IS NULL OR char_length(end_reason) <= 32)
);
CREATE INDEX calls_open ON calls (started_at) WHERE ended_at IS NULL;
CREATE INDEX calls_conversation ON calls (conversation_id, started_at DESC);

CREATE TABLE call_participants (
    call_id uuid NOT NULL REFERENCES calls (id) ON DELETE CASCADE,
    user_id uuid NOT NULL REFERENCES users (id),
    joined_at timestamptz NOT NULL DEFAULT now(),
    left_at timestamptz,
    PRIMARY KEY (call_id, user_id, joined_at)
);
CREATE INDEX call_participants_open ON call_participants (call_id) WHERE left_at IS NULL;

-- "The author started the group's voice chat" history line.
ALTER TABLE messages DROP CONSTRAINT messages_service_code_check;
ALTER TABLE messages ADD CONSTRAINT messages_service_code_check CHECK (service_code IN (
    'group_created', 'member_added', 'member_removed', 'member_left',
    'group_renamed', 'call_ended', 'call_missed', 'call_declined',
    'message_pinned', 'group_avatar', 'voice_started'));
