-- Точное числовое хранение времени сообщений (наносекунды Unix) вместо лексикографического сравнения RFC3339
ALTER TABLE messages ADD COLUMN created_at_ns INTEGER NOT NULL DEFAULT 0;

CREATE INDEX IF NOT EXISTS idx_messages_channel_created_ns
    ON messages(channel_id, created_at_ns ASC);
CREATE INDEX IF NOT EXISTS idx_messages_channel_created_ns_desc
    ON messages(channel_id, created_at_ns DESC);
