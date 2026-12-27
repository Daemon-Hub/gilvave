CREATE INDEX idx_messages_channel_history ON messages(channel_id, created_at_ns DESC, id DESC);
DROP INDEX IF EXISTS idx_messages_channel_created_ns;
DROP INDEX IF EXISTS idx_messages_channel_created_ns_desc;
