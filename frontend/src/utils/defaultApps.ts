import { defaultAppProfileIds } from "../config/appIdentity";

/**
 * Default target Profile brand ids, derived from the shared brand registry
 * (`default_profile: true`). Web-only brands never appear here.
 */
export const DEFAULT_APP_PROFILE_IDS: readonly string[] = defaultAppProfileIds;

export function isDefaultAppProfileId(profileId: string) {
  return DEFAULT_APP_PROFILE_IDS.includes(profileId);
}
