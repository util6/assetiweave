CREATE TABLE IF NOT EXISTS conversation_birth_certificates (
  adapter_id TEXT NOT NULL,
  external_id TEXT NOT NULL,
  instance_id TEXT NOT NULL,
  origin TEXT NOT NULL,
  execution_purpose TEXT,
  disposition TEXT NOT NULL,
  created_at TEXT NOT NULL,
  PRIMARY KEY (adapter_id, external_id)
);
