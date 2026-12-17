# Failure and rollback posture

- Forward-fix first: a broken release gets a new patch version, keeping previous versions and tags intact.
- npm: `npm deprecate` the bad version and point `latest` back; keep the version published.
- Play: halt the staged rollout, fix, ship next build number; staged rollout defaults 10 -> 50 -> 100 when the profile enables it.
- Netlify: lock auto-publish, publish the previous deploy, fix forward.
- Electron feed: pull/point the feed at the prior installer only if the app is unusable; otherwise forward-fix; use only a version the updater has yet to see.
- A release that fails mid-flight: report exactly which step and item, what is already irreversible (pushed tag? published package?), and the safe continuation. Check the state before retrying.
