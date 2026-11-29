ALTER TABLE accounts ADD COLUMN nickname TEXT NOT NULL DEFAULT 'Player 0000'
  CHECK (length(nickname) BETWEEN 1 AND 32);

UPDATE accounts SET nickname = printf('Player %04d', abs(random() % 10000));
