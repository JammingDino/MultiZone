// Apart from the zones and skills themselves, so starting the app doesn't load their text to learn there is nothing to seed.

/** Bump when the shipped curated set changes so existing installs re-seed the
 * library (idempotent — stable ids overwrite, user snapshots are untouched). */
export const CURATED_LIBRARY_VERSION = 13;

/**
 * Highest version of the built-in set that has been seeded. Bumped whenever a
 * skill is *added* to defaultSkills.ts, so an install that seeded an earlier set picks the new
 * one up — one-time seeding alone would mean only brand-new installs ever see
 * anything added later.
 *
 * 1 — `about-this-app` (0.9.11).
 * 2 — `frontend-design` retired (0.23.3); see `RETIRED_SKILLS` in retiredSkills.ts.
 * 3 — `about-this-app` names the settings as they are now; see `OUTDATED_SKILLS` in retiredSkills.ts.
 * 4 — `about-this-app` tells of Archive and usage by project.
 * 5 — `about-this-app` tells of goals' Merge and Try again, automations' Try again, a quiet model and the looks.
 * 6 — `about-this-app` has one Automations page, with the schedules in it.
 * 7 — `about-this-app` has a short description.
 */
export const SKILL_SEED_VERSION = 7;
