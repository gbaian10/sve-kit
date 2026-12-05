export interface Session {
  id: string
  hash: string
}

export const activeSession = `EXISTS (
  SELECT 1 FROM account_sessions WHERE account_id = ? AND token_hash = ? AND expires_at > ?
)`

export function sessionArgs(session: Session): [string, string, number] {
  return [session.id, session.hash, Date.now()]
}
