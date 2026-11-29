CREATE TABLE accounts (
  id TEXT PRIMARY KEY NOT NULL,
  created_at INTEGER NOT NULL
) STRICT;

CREATE TABLE account_identities (
  provider TEXT NOT NULL CHECK (provider IN ('google', 'discord')),
  subject TEXT NOT NULL,
  account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
  name TEXT NOT NULL,
  email TEXT,
  PRIMARY KEY (provider, subject),
  UNIQUE (account_id, provider)
) STRICT;

CREATE TABLE account_sessions (
  token_hash TEXT PRIMARY KEY NOT NULL,
  account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
  expires_at INTEGER NOT NULL
) STRICT;

CREATE INDEX account_sessions_owner ON account_sessions(account_id);
CREATE INDEX account_sessions_expiration ON account_sessions(expires_at);

CREATE TABLE account_oauth_flows (
  state_hash TEXT PRIMARY KEY NOT NULL,
  browser_hash TEXT NOT NULL,
  provider TEXT NOT NULL CHECK (provider IN ('google', 'discord')),
  verifier TEXT NOT NULL,
  link_session TEXT REFERENCES account_sessions(token_hash) ON DELETE CASCADE,
  expires_at INTEGER NOT NULL
) STRICT;

CREATE INDEX account_oauth_link_session ON account_oauth_flows(link_session);
CREATE INDEX account_oauth_expiration ON account_oauth_flows(expires_at);

CREATE TABLE account_decks (
  account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
  id TEXT NOT NULL,
  version TEXT NOT NULL,
  payload TEXT NOT NULL CHECK (json_valid(payload)),
  PRIMARY KEY (account_id, id)
) STRICT;

CREATE TABLE account_deck_imports (
  account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
  fingerprint TEXT NOT NULL,
  request_id TEXT NOT NULL,
  deck_id TEXT NOT NULL,
  PRIMARY KEY (account_id, fingerprint)
) STRICT;

CREATE TABLE account_deck_shares (
  code TEXT PRIMARY KEY NOT NULL,
  account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
  deck_id TEXT NOT NULL,
  version TEXT NOT NULL,
  payload TEXT NOT NULL CHECK (json_valid(payload)),
  UNIQUE (account_id, deck_id, version)
) STRICT;
