-- Таблица друзей (offline cache)
CREATE TABLE IF NOT EXISTS friends (
    id TEXT PRIMARY KEY,
    username VARCHAR(100) NOT NULL,
    display_name VARCHAR(100) NOT NULL,
    avatar TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
