export const SITE_BUILD = {
  deploy: import.meta.env.SVE_SITE_DEPLOY,
  version: import.meta.env.SVE_SITE_VERSION,
  commit: import.meta.env.SVE_SITE_COMMIT,
} as const
